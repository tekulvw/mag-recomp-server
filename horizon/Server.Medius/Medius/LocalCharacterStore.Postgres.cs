using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using Npgsql;
using NpgsqlTypes;

namespace Server.Medius
{
    /// <summary>Counts and a digest of one store's canonical contents; never player data.</summary>
    public sealed record CharacterStoreSummary(int Characters, int Receipts, int MatchRows, string Digest, int VoiceSanctions = 0)
    {
        public string Describe() => $"{Characters} characters, {Receipts} reward receipts, {MatchRows} match rows, " +
            (VoiceSanctions > 0 ? $"{VoiceSanctions} voice sanctions, " : "") + $"digest {Digest}";
    }

    /// <summary>How <c>character-store import</c> treats a database that is not empty.</summary>
    public sealed record CharacterImportOptions(bool Replace = false, bool DiscardPostgresChanges = false);

    public enum CharacterImportAction
    {
        /// <summary>The database is empty: copy the JSON store in.</summary>
        Import,
        /// <summary>The database already holds exactly the JSON contents: write nothing.</summary>
        Unchanged,
        /// <summary>Delete the database's rows and copy the JSON store in (<c>--replace</c>).</summary>
        Replace,
        /// <summary>Write nothing and fail; <see cref="CharacterImportPlan.Reason"/> says why.</summary>
        Refused,
    }

    /// <summary>
    /// What an import does: both stores' counts and digests (<see cref="Target"/> null when the database is
    /// empty), the last recorded import, whether the server wrote after it, and how many records differ.
    /// </summary>
    public sealed record CharacterImportPlan(CharacterStoreSummary Source, CharacterStoreSummary Target, CharacterImportAction Action,
        DateTime? LastImportAt, bool ChangedSinceImport, int Differences, string Reason);

    /// <summary>An import's plan and the database's contents after it.</summary>
    public sealed record CharacterImportResult(CharacterImportPlan Plan, CharacterStoreSummary After);

    /// <summary>
    /// How a JSON export compares with the PostgreSQL contents it was written from. Characters (with their
    /// kits and progression), voice sanctions, and every match row the JSON store still needs with its
    /// receipts are compared exactly; <see cref="Differences"/> names each record missing or differing,
    /// so empty means the export is a complete rollback copy. Settled history (finalized or abandoned match
    /// rows, whole with their receipts) that PostgreSQL keeps beyond the JSON store's bound is counted in
    /// <see cref="TrimmedMatchRows"/> and <see cref="TrimmedReceipts"/> instead, as the JSON store's own
    /// compaction would have dropped it.
    /// </summary>
    public sealed record CharacterExportComparison(IReadOnlyList<string> Differences, int TrimmedMatchRows, int TrimmedReceipts)
    {
        public string DescribeTrimmed() => $"{TrimmedMatchRows} settled match rows with {TrimmedReceipts} reward receipts";
    }

    /// <summary>An export: PostgreSQL's contents as read, the JSON store as written and read back, and how they compare.</summary>
    public sealed record CharacterExportResult(CharacterStoreSummary Source, CharacterStoreSummary Exported, CharacterExportComparison Comparison);

    public sealed partial class LocalCharacterStore
    {
        /// <summary>A store over PostgreSQL. Rules, catalogs and policy properties behave exactly as for the
        /// JSON file; see docs/superpowers/specs/2026-11-25-postgres-character-store-design.md.</summary>
        public static LocalCharacterStore ForPostgres(PostgresCharacterDatabase database) => new LocalCharacterStore(database);

        private LocalCharacterStore(PostgresCharacterDatabase database)
        {
            _path = null;
            _committer = new AtomicCharacterStoreCommitter();
            _backend = new PostgresBackend(this, database ?? throw new ArgumentNullException(nameof(database)));
        }

        /// <summary>"json" or "postgres".</summary>
        public string BackendName => _backend is PostgresBackend ? "postgres" : "json";

        private const string CharacterColumns = "id, account, name, faction, head_id, voice_id, flags, universe_id, np_id, experience, level, " +
            "skill_points, owned_skills, unlocked_items, last_used_loadout, loadout_layout_revision, leadership_level, nominations, " +
            "matches_since_last_command, leadership_points, leadership_level_floor, slot, deleted_at, original_name, respec_count, respec_points";

        private sealed class PostgresBackend : ICharacterBackend
        {
            internal readonly LocalCharacterStore Store;
            internal readonly PostgresCharacterDatabase Database;
            public PostgresBackend(LocalCharacterStore store, PostgresCharacterDatabase database) { Store = store; Database = database; }

            public IReadOnlyList<StoredCharacter> ReadAll() => Read("SELECT " + CharacterColumns + " FROM mag.characters ORDER BY id", null);
            public IReadOnlyList<StoredCharacter> ReadForAccount(string account, bool includeDeleted) =>
                Read("SELECT " + CharacterColumns + " FROM mag.characters WHERE account = @account" +
                    (includeDeleted ? "" : " AND deleted_at IS NULL") + " ORDER BY deleted_at IS NOT NULL, slot, id", account);

            public StoredCharacter ReadPublicCharacter(uint id) => Read("SELECT " + CharacterColumns +
                " FROM mag.characters WHERE id = @id AND deleted_at IS NULL", null, id).SingleOrDefault();

            private IReadOnlyList<StoredCharacter> Read(string sql, string account, uint? id = null)
            {
                try
                {
                    using var connection = Database.OpenConnection();
                    using var command = new NpgsqlCommand(sql, connection);
                    if (account != null) command.Parameters.Add(Text("account", account));
                    if (id.HasValue) command.Parameters.Add(Typed("id", NpgsqlDbType.Bigint, (long)id.Value));
                    var characters = ReadCharacters(command);
                    LoadLoadouts(connection, null, characters);
                    foreach (var character in characters) Store.PrepareLoaded(character);
                    return characters;
                }
                catch (Exception e) { throw Database.Translate(e); }
            }

            public StoreSession Open(StoreScope scope) => new PostgresSession(this, scope);
        }

        private void PrepareLoaded(StoredCharacter character)
        {
            if (!Valid(character, 3)) throw new InvalidDataException("Character-store row violates the local account policy.");
            PrepareCharacter(character);
        }

        /// <summary>One transaction. The account's character row is locked, so all writes for one character
        /// serialize in the database while other characters proceed in parallel.</summary>
        private sealed class PostgresSession : StoreSession
        {
            private readonly PostgresBackend _backend;
            private readonly NpgsqlConnection _connection;
            private readonly NpgsqlTransaction _transaction;
            private readonly HashSet<uint> _loadedCharacters = new();
            private readonly Dictionary<uint, string> _originals = new();
            private readonly HashSet<string> _loadedReceipts = new(StringComparer.Ordinal);
            private (string Operation, string Account, uint CharacterId, string Before)? _audit;
            private bool _committed;

            public PostgresSession(PostgresBackend backend, StoreScope scope)
            {
                _backend = backend;
                var database = backend.Database;
                _connection = database.OpenConnection();
                try
                {
                    _transaction = _connection.BeginTransaction();
                    // Creation, deletion and restore change which slots and names an account holds, which no
                    // existing row lock covers; they serialize per account, and the read below sees the winner.
                    if (scope.Name != null && scope.Account != null)
                    {
                        using var account = new NpgsqlCommand("SELECT pg_advisory_xact_lock(hashtext('mag-account:' || @account))",
                            _connection, _transaction);
                        account.Parameters.Add(Text("account", scope.Account));
                        account.ExecuteNonQuery();
                    }
                    using var characters = new NpgsqlCommand("SELECT " + CharacterColumns + " FROM mag.characters " +
                        (scope.RewardId != null ? "WHERE account = @account AND id = @id FOR NO KEY UPDATE" :
                        "WHERE account = @account OR (@name::text IS NOT NULL AND lower(name) = lower(@name::text)) ORDER BY id FOR NO KEY UPDATE"),
                        _connection, _transaction);
                    characters.Parameters.Add(Text("account", scope.Account ?? ""));
                    if (scope.RewardId != null) characters.Parameters.Add(Typed("id", NpgsqlDbType.Bigint, (long)scope.CharacterId));
                    else characters.Parameters.Add(Text("name", scope.Name));
                    var list = ReadCharacters(characters);
                    LoadLoadouts(_connection, _transaction, list);
                    foreach (var character in list)
                    {
                        backend.Store.PrepareLoaded(character);
                        _loadedCharacters.Add(character.Id);
                        // Reward scopes contain only the target. Creation and
                        // administrative operations may load unrelated slots.
                        if (scope.RewardId == null)
                            _originals.Add(character.Id, JsonSerializer.Serialize(character, JsonOptions));
                    }
                    var receipts = new Dictionary<string, RewardReceipt>(StringComparer.Ordinal);
                    var progress = new Dictionary<string, MatchRewardProgress>(StringComparer.Ordinal);
                    if (scope.RewardId != null)
                    {
                        using var receipt = new NpgsqlCommand("SELECT r.reward_id, c.account, r.character_id, r.match_key, r.kind, r.units, " +
                            "r.leadership::text, r.frago, r.outcome::text FROM mag.reward_receipts r JOIN mag.characters c ON c.id = r.character_id " +
                            "WHERE r.reward_id = @reward", _connection, _transaction);
                        receipt.Parameters.Add(Text("reward", scope.RewardId));
                        foreach (var (id, row) in ReadReceipts(receipt)) { receipts[id] = row; _loadedReceipts.Add(id); }
                    }
                    var owner = list.SingleOrDefault(c => c.Account == scope.Account && c.Id == scope.CharacterId);
                    if (scope.MatchKey != null && owner != null)
                    {
                        using var match = new NpgsqlCommand("SELECT character_id, match_key, experience, fraction, frago_points, finalized, last_reward_at " +
                            "FROM mag.match_progress WHERE character_id = @character AND match_key = @match FOR NO KEY UPDATE", _connection, _transaction);
                        match.Parameters.Add(new NpgsqlParameter("character", NpgsqlDbType.Bigint) { Value = (long)owner.Id });
                        match.Parameters.Add(Text("match", scope.MatchKey));
                        foreach (var row in ReadProgress(match, id => owner.Account))
                            progress[MatchProgressKey(row.Account, row.CharacterId, row.MatchKey)] = row;
                    }
                    // Only moderation reads (and locks) the account's sanctions; other operations leave them alone.
                    var sanctions = scope.VoiceSanctions ? LoadVoiceSanctionRows(_connection, _transaction, scope.Account) : null;
                    Document = new Document { SchemaVersion = 3, Account = "player", DisplayName = "Player", Characters = list,
                        RewardReceipts = receipts, MatchRewardProgress = progress, VoiceSanctions = sanctions };
                }
                catch (Exception e)
                {
                    _transaction?.Dispose();
                    _connection.Dispose();
                    throw database.Translate(e);
                }
            }

            public override int? CharacterLimit => null;

            public override uint NextCharacterId()
            {
                try
                {
                    using var command = new NpgsqlCommand("SELECT nextval('mag.character_ids')", _connection, _transaction);
                    return checked((uint)(long)command.ExecuteScalar());
                }
                catch (Exception e) { throw _backend.Database.Translate(e); }
            }

            public override string Backup(string backupDirectory, string operation, string account, uint characterId, string label)
            {
                Journal(operation, account, characterId);
                return "mag.admin_changes";
            }

            public override void Journal(string operation, string account, uint characterId)
            {
                var before = Document.Characters.Single(c => c.Account == account && c.Id == characterId);
                if (operation == "character-purge")
                {
                    try
                    {
                        // Upgrade only the doomed row. Wait for in-flight KEY SHARE writers,
                        // then read their committed totals in a fresh statement before cascade.
                        using var hold = new NpgsqlCommand("SELECT id FROM mag.characters WHERE id=@id FOR UPDATE", _connection, _transaction);
                        hold.Parameters.Add(Typed("id", NpgsqlDbType.Bigint, (long)characterId));
                        hold.ExecuteScalar();
                        LoadCareer(_connection, _transaction, new() { before });
                    }
                    catch (Exception e) { throw _backend.Database.Translate(e); }
                }
                _audit = (operation, account, characterId, JsonSerializer.Serialize(before, JsonOptions));
            }

            public override void Commit(string touchedProgress = null)
            {
                if (_committed) throw new InvalidOperationException("Character-store session already committed.");
                var store = _backend.Store;
                try
                {
                    // A purged character: its kits, match rows, receipts and history cascade.
                    foreach (uint removed in _loadedCharacters.Where(id => Document.Characters.All(c => c.Id != id)))
                    {
                        using var purge = new NpgsqlCommand("DELETE FROM mag.characters WHERE id = @id", _connection, _transaction);
                        purge.Parameters.Add(Typed("id", NpgsqlDbType.Bigint, (long)removed));
                        if (purge.ExecuteNonQuery() != 1) throw new CharacterStoreConflictException("Character row changed concurrently.");
                    }
                    foreach (var character in Document.Characters)
                    {
                        if (_originals.TryGetValue(character.Id, out string before) &&
                            before == JsonSerializer.Serialize(character, JsonOptions)) continue;
                        if (store.ProgressionCatalog != null) { character.Experience ??= 0; character.Level ??= 1; }
                        WriteCharacter(_connection, _transaction, character, insert: !_loadedCharacters.Contains(character.Id));
                    }
                    var newReceipts = Document.RewardReceipts.Where(e => !_loadedReceipts.Contains(e.Key)).ToList();
                    if (touchedProgress != null && Document.MatchRewardProgress.TryGetValue(touchedProgress, out var row))
                    {
                        string resultKind = newReceipts.Select(e => e.Value)
                            .Where(r => r.CharacterId == row.CharacterId && r.MatchKey == row.MatchKey && MagProgressionCatalog.IsFinalRewardKind(r.Kind))
                            .Select(r => r.Kind).LastOrDefault();
                        WriteProgress(_connection, _transaction, row, resultKind, store.Clock());
                    }
                    foreach (var (id, receipt) in newReceipts)
                        if (!InsertReceipt(_connection, _transaction, id, receipt, null))
                            throw new CharacterStoreConflictException("Reward receipt committed concurrently.");
                    if (_audit is { } change)
                    {
                        var (operation, account, characterId, before) = change;
                        var after = Document.Characters.SingleOrDefault(c => c.Id == characterId);
                        using var audit = new NpgsqlCommand("INSERT INTO mag.admin_changes (operation, account, character_id, before, after) " +
                            "VALUES (@operation, @account, @character, @before, @after)", _connection, _transaction);
                        audit.Parameters.Add(Text("operation", operation));
                        audit.Parameters.Add(Text("account", account));
                        audit.Parameters.Add(Typed("character", NpgsqlDbType.Bigint, (long)characterId));
                        audit.Parameters.Add(new NpgsqlParameter("before", NpgsqlDbType.Jsonb) { Value = before });
                        audit.Parameters.Add(new NpgsqlParameter("after", NpgsqlDbType.Jsonb)
                            { Value = after == null ? "{}" : JsonSerializer.Serialize(after, JsonOptions) });
                        audit.ExecuteNonQuery();
                    }
                }
                catch (Exception e) { throw _backend.Database.Translate(e); }
                CommitTransaction();
            }

            public override string CommitVoiceSanctions(string account, string operation, string before, string after, string backupDirectory)
            {
                if (_committed) throw new InvalidOperationException("Character-store session already committed.");
                try
                {
                    WriteVoiceSanctions(_connection, _transaction, account, Document.VoiceSanctions ?? new List<StoredVoiceSanction>(),
                        operation, before, after);
                    // A moderation change is durable once the primary has flushed it; it does not wait for a
                    // synchronous standby. Live CNPG runs synchronous replication (ANY 1, preferred
                    // durability): a standby slow to acknowledge held a voice mute's COMMIT past the
                    // command timeout, so an applied mute was reported as failed and the portal timed out.
                    // The standby still receives the change by streaming; only a failover in the moment
                    // before it does could lose the sanction, which the operator sees in the list.
                    // Character and reward commits keep waiting for the standby.
                    using var local = new NpgsqlCommand("SET LOCAL synchronous_commit TO local", _connection, _transaction);
                    local.ExecuteNonQuery();
                }
                catch (Exception e) { throw _backend.Database.Translate(e); }
                CommitTransaction();
                return "mag.admin_changes";
            }

            /// <summary>COMMIT. A failure here, unlike one in the statements before it, leaves the outcome
            /// unknown: the primary may have saved the change and been waiting for its standby.</summary>
            private void CommitTransaction()
            {
                try { _transaction.Commit(); }
                catch (Exception e)
                {
                    var translated = _backend.Database.Translate(e);
                    if (translated is CharacterStoreUnavailableException)
                        throw new CharacterStoreCommitUncertainException(
                            "Character database stopped answering during commit; the change may have been saved.", e);
                    throw translated;
                }
                _committed = true;
            }

            public override void Dispose()
            {
                _transaction.Dispose(); // rolls back unless committed
                _connection.Dispose();
            }
        }

        // ---- Row mapping ----

        private static NpgsqlParameter Text(string name, string value) =>
            new NpgsqlParameter(name, NpgsqlDbType.Text) { Value = (object)value ?? DBNull.Value };
        private static NpgsqlParameter Typed(string name, NpgsqlDbType type, object value) =>
            new NpgsqlParameter(name, type) { Value = value ?? DBNull.Value };

        private static List<StoredCharacter> ReadCharacters(NpgsqlCommand command)
        {
            var list = new List<StoredCharacter>();
            using var r = command.ExecuteReader();
            while (r.Read()) list.Add(ReadCharacterRow(r));
            return list;
        }

        private static StoredCharacter ReadCharacterRow(NpgsqlDataReader r)
        {
            byte? Small(int i) => r.IsDBNull(i) ? null : checked((byte)r.GetInt16(i));
            uint[] Mask(int i) => r.IsDBNull(i) ? null : r.GetFieldValue<long[]>(i).Select(v => checked((uint)v)).ToArray();
            return new StoredCharacter
            {
                Id = checked((uint)r.GetInt64(0)), Account = r.GetString(1), Name = r.GetString(2),
                Faction = Small(3).Value, HeadId = Small(4).Value, VoiceId = Small(5).Value, Flags = Small(6).Value,
                UniverseId = checked((uint)r.GetInt64(7)), NpId = r.GetFieldValue<byte[]>(8),
                Experience = r.IsDBNull(9) ? null : r.GetInt32(9), Level = Small(10), SkillPoints = Small(11),
                OwnedSkills = Mask(12), UnlockedItems = Mask(13), LastUsedLoadout = Small(14).Value,
                LoadoutLayoutRevision = decimal.ToUInt64(r.GetDecimal(15)), Slot = Small(21).Value,
                DeletedAt = r.IsDBNull(22) ? null : new DateTimeOffset(DateTime.SpecifyKind(r.GetDateTime(22), DateTimeKind.Utc)).ToUnixTimeSeconds(),
                OriginalName = r.IsDBNull(23) ? null : r.GetString(23),
                RespecCount = Small(24), RespecPoints = r.IsDBNull(25) ? null : checked((uint)r.GetInt64(25)),
                Leadership = r.IsDBNull(16) ? null : new StoredLeadershipRecord
                {
                    LeadershipLevel = Small(16).Value, Nominations = Small(17).Value, MatchesSinceLastCommand = Small(18).Value,
                    LeadershipPoints = r.IsDBNull(19) ? null : checked((uint)r.GetInt64(19)), LeadershipLevelFloor = Small(20)
                }
            };
        }

        private static StoredLoadout ReadLoadoutRow(NpgsqlDataReader r) =>
            new() { UpdateId = checked((byte)r.GetInt16(2)), Items = r.GetFieldValue<short[]>(3) };

        private static void LoadLoadouts(NpgsqlConnection connection, NpgsqlTransaction transaction, List<StoredCharacter> characters)
        {
            if (characters.Count == 0) return;
            var byId = characters.ToDictionary(c => c.Id);
            using var command = new NpgsqlCommand("SELECT character_id, slot, update_id, items FROM mag.character_loadouts " +
                "WHERE character_id = ANY(@ids) ORDER BY character_id, slot", connection, transaction);
            command.Parameters.Add(new NpgsqlParameter("ids", NpgsqlDbType.Array | NpgsqlDbType.Bigint) { Value = characters.Select(c => (long)c.Id).ToArray() });
            var rows = new Dictionary<uint, StoredLoadout[]>();
            using (var r = command.ExecuteReader())
                while (r.Read())
                {
                    uint id = checked((uint)r.GetInt64(0));
                    if (!rows.TryGetValue(id, out var kits)) rows[id] = kits = new StoredLoadout[5];
                    kits[r.GetInt16(1)] = ReadLoadoutRow(r);
                }
            foreach (var (id, kits) in rows)
            {
                if (kits.Any(k => k == null)) throw new InvalidDataException("Character-store loadout rows are incomplete.");
                byId[id].Loadouts = kits;
            }
        }

        private static void WriteCharacter(NpgsqlConnection connection, NpgsqlTransaction transaction, StoredCharacter c, bool insert)
        {
            string sql = insert
                ? "INSERT INTO mag.characters (" + CharacterColumns + ") VALUES (@id, @account, @name, @faction, @head, @voice, @flags, @universe, " +
                  "@np, @experience, @level, @skill_points, @owned_skills, @unlocked_items, @last_used, @layout, @leadership_level, @nominations, " +
                  "@recency, @leadership_points, @leadership_floor, @slot, @deleted_at, @original_name, @respec_count, @respec_points)"
                : "UPDATE mag.characters SET account = @account, name = @name, faction = @faction, head_id = @head, voice_id = @voice, " +
                  "flags = @flags, universe_id = @universe, np_id = @np, experience = @experience, level = @level, skill_points = @skill_points, " +
                  "owned_skills = @owned_skills, unlocked_items = @unlocked_items, last_used_loadout = @last_used, loadout_layout_revision = @layout, " +
                  "leadership_level = @leadership_level, nominations = @nominations, matches_since_last_command = @recency, " +
                  "leadership_points = @leadership_points, leadership_level_floor = @leadership_floor, slot = @slot, deleted_at = @deleted_at, original_name = @original_name, " +
                  "respec_count = @respec_count, respec_points = @respec_points, " +
                  "revision = revision + 1, updated_at = now() " +
                  "WHERE id = @id";
            using (var command = new NpgsqlCommand(sql, connection, transaction))
            {
                var p = command.Parameters;
                p.Add(Typed("id", NpgsqlDbType.Bigint, (long)c.Id));
                p.Add(Text("account", c.Account));
                p.Add(Text("name", c.Name));
                p.Add(Typed("faction", NpgsqlDbType.Smallint, (short)c.Faction));
                p.Add(Typed("head", NpgsqlDbType.Smallint, (short)c.HeadId));
                p.Add(Typed("voice", NpgsqlDbType.Smallint, (short)c.VoiceId));
                p.Add(Typed("flags", NpgsqlDbType.Smallint, (short)c.Flags));
                p.Add(Typed("universe", NpgsqlDbType.Bigint, (long)c.UniverseId));
                p.Add(Typed("np", NpgsqlDbType.Bytea, c.NpId));
                p.Add(Typed("experience", NpgsqlDbType.Integer, c.Experience));
                p.Add(Typed("level", NpgsqlDbType.Smallint, c.Level is byte level ? (short)level : null));
                p.Add(Typed("skill_points", NpgsqlDbType.Smallint, c.SkillPoints is byte points ? (short)points : null));
                p.Add(Typed("owned_skills", NpgsqlDbType.Array | NpgsqlDbType.Bigint, c.OwnedSkills?.Select(v => (long)v).ToArray()));
                p.Add(Typed("unlocked_items", NpgsqlDbType.Array | NpgsqlDbType.Bigint, c.UnlockedItems?.Select(v => (long)v).ToArray()));
                p.Add(Typed("last_used", NpgsqlDbType.Smallint, (short)c.LastUsedLoadout));
                p.Add(Typed("layout", NpgsqlDbType.Numeric, (decimal)c.LoadoutLayoutRevision));
                var lead = c.Leadership;
                p.Add(Typed("leadership_level", NpgsqlDbType.Smallint, lead == null ? null : (short)lead.LeadershipLevel));
                p.Add(Typed("nominations", NpgsqlDbType.Smallint, lead == null ? null : (short)lead.Nominations));
                p.Add(Typed("recency", NpgsqlDbType.Smallint, lead == null ? null : (short)lead.MatchesSinceLastCommand));
                p.Add(Typed("leadership_points", NpgsqlDbType.Bigint, lead?.LeadershipPoints is uint lp ? (long)lp : null));
                p.Add(Typed("leadership_floor", NpgsqlDbType.Smallint, lead?.LeadershipLevelFloor is byte floor ? (short)floor : null));
                p.Add(Typed("slot", NpgsqlDbType.Smallint, (short)c.Slot));
                p.Add(Typed("deleted_at", NpgsqlDbType.TimestampTz,
                    c.DeletedAt is long deleted ? DateTimeOffset.FromUnixTimeSeconds(deleted).UtcDateTime : null));
                p.Add(Text("original_name", c.OriginalName));
                p.Add(Typed("respec_count", NpgsqlDbType.Smallint, c.RespecCount is byte respecs ? (short)respecs : null));
                p.Add(Typed("respec_points", NpgsqlDbType.Bigint, c.RespecPoints is uint balance ? (long)balance : null));
                if (command.ExecuteNonQuery() != 1) throw new CharacterStoreConflictException("Character row changed concurrently.");
            }
            if (c.Loadouts == null)
            {
                if (insert) return;
                using var clear = new NpgsqlCommand("DELETE FROM mag.character_loadouts WHERE character_id = @id", connection, transaction);
                clear.Parameters.Add(Typed("id", NpgsqlDbType.Bigint, (long)c.Id));
                clear.ExecuteNonQuery();
                return;
            }
            for (int slot = 0; slot < c.Loadouts.Length; slot++)
            {
                using var kit = new NpgsqlCommand("INSERT INTO mag.character_loadouts (character_id, slot, update_id, items) " +
                    "VALUES (@id, @slot, @update, @items) ON CONFLICT (character_id, slot) DO UPDATE SET update_id = EXCLUDED.update_id, " +
                    "items = EXCLUDED.items", connection, transaction);
                kit.Parameters.Add(Typed("id", NpgsqlDbType.Bigint, (long)c.Id));
                kit.Parameters.Add(Typed("slot", NpgsqlDbType.Smallint, (short)slot));
                kit.Parameters.Add(Typed("update", NpgsqlDbType.Smallint, (short)c.Loadouts[slot].UpdateId));
                kit.Parameters.Add(Typed("items", NpgsqlDbType.Array | NpgsqlDbType.Smallint, c.Loadouts[slot].Items));
                kit.ExecuteNonQuery();
            }
        }

        private static void WriteProgress(NpgsqlConnection connection, NpgsqlTransaction transaction, MatchRewardProgress row, string resultKind,
            DateTimeOffset now)
        {
            DateTime rewarded = row.LastRewardAt is long seconds ? DateTimeOffset.FromUnixTimeSeconds(seconds).UtcDateTime : now.UtcDateTime;
            using var command = new NpgsqlCommand("INSERT INTO mag.match_progress (character_id, match_key, experience, fraction, frago_points, " +
                "finalized, result_kind, first_reward_at, last_reward_at) VALUES (@character, @match, @experience, @fraction, @frago, @finalized, " +
                "@result, @rewarded, @rewarded) ON CONFLICT (character_id, match_key) DO UPDATE SET experience = EXCLUDED.experience, " +
                "fraction = EXCLUDED.fraction, frago_points = EXCLUDED.frago_points, finalized = EXCLUDED.finalized, " +
                "result_kind = coalesce(EXCLUDED.result_kind, mag.match_progress.result_kind), last_reward_at = EXCLUDED.last_reward_at",
                connection, transaction);
            AddProgress(command, row, resultKind, rewarded);
            command.ExecuteNonQuery();
        }

        private static void AddProgress(NpgsqlCommand command, MatchRewardProgress row, string resultKind, DateTime rewarded)
        {
            var p = command.Parameters;
            p.Add(Typed("character", NpgsqlDbType.Bigint, (long)row.CharacterId));
            p.Add(Text("match", row.MatchKey));
            p.Add(Typed("experience", NpgsqlDbType.Integer, row.Experience));
            p.Add(Typed("fraction", NpgsqlDbType.Real, row.Fraction));
            p.Add(Typed("frago", NpgsqlDbType.Integer, row.FragoPoints));
            p.Add(Typed("finalized", NpgsqlDbType.Boolean, row.Finalized));
            p.Add(Text("result", resultKind));
            p.Add(Typed("rewarded", NpgsqlDbType.TimestampTz, rewarded));
        }

        /// <summary>Inserts one receipt; false when the reward id was already committed.</summary>
        private static bool InsertReceipt(NpgsqlConnection connection, NpgsqlTransaction transaction, string id, RewardReceipt receipt, DateTime? committedAt)
        {
            using var command = new NpgsqlCommand("INSERT INTO mag.reward_receipts (reward_id, character_id, match_key, kind, units, leadership, " +
                "frago, outcome, committed_at) VALUES (@id, @character, @match, @kind, @units, @leadership, @frago, @outcome, " +
                "coalesce(@committed, now())) ON CONFLICT (reward_id) DO NOTHING", connection, transaction);
            var p = command.Parameters;
            p.Add(Text("id", id));
            p.Add(Typed("character", NpgsqlDbType.Bigint, (long)receipt.CharacterId));
            p.Add(Text("match", receipt.MatchKey));
            p.Add(Text("kind", receipt.Kind));
            p.Add(Typed("units", NpgsqlDbType.Integer, receipt.Units));
            p.Add(Typed("leadership", NpgsqlDbType.Jsonb, receipt.Leadership == null ? null : JsonSerializer.Serialize(receipt.Leadership, JsonOptions)));
            p.Add(Typed("frago", NpgsqlDbType.Boolean, receipt.Frago));
            p.Add(Typed("outcome", NpgsqlDbType.Jsonb, JsonSerializer.Serialize(receipt.Snapshot, JsonOptions)));
            p.Add(Typed("committed", NpgsqlDbType.TimestampTz, committedAt));
            return command.ExecuteNonQuery() == 1;
        }

        private static List<(string Id, RewardReceipt Receipt)> ReadReceipts(NpgsqlCommand command)
        {
            var list = new List<(string, RewardReceipt)>();
            using var r = command.ExecuteReader();
            while (r.Read())
                list.Add((r.GetString(0), new RewardReceipt
                {
                    Account = r.GetString(1), CharacterId = checked((uint)r.GetInt64(2)), MatchKey = r.GetString(3), Kind = r.GetString(4),
                    Units = r.GetInt32(5),
                    Leadership = r.IsDBNull(6) ? null : JsonSerializer.Deserialize<GameplayLeadershipResult>(r.GetString(6), JsonOptions),
                    Frago = r.IsDBNull(7) ? null : r.GetBoolean(7),
                    Snapshot = JsonSerializer.Deserialize<ProgressionRewardOutcome>(r.GetString(8), JsonOptions)
                }));
            return list;
        }

        private static List<MatchRewardProgress> ReadProgress(NpgsqlCommand command, Func<uint, string> accountOf, bool includeStatistics = false)
        {
            var list = new List<MatchRewardProgress>();
            using var r = command.ExecuteReader();
            int Col(string name) => r.GetOrdinal(name);
            while (r.Read())
            {
                uint id = checked((uint)r.GetInt64(Col("character_id")));
                list.Add(new MatchRewardProgress
                {
                    Account = accountOf(id), CharacterId = id, MatchKey = r.GetString(Col("match_key")),
                    Experience = r.GetInt32(Col("experience")), Fraction = r.GetFloat(Col("fraction")),
                    FragoPoints = r.IsDBNull(Col("frago_points")) ? null : r.GetInt32(Col("frago_points")),
                    Finalized = r.GetBoolean(Col("finalized")),
                    CareerSheet = includeStatistics ? ReadStatistics<GameplayStatistics>(r, "sheet") : null,
                    LastRewardAt = new DateTimeOffset(DateTime.SpecifyKind(r.GetDateTime(Col("last_reward_at")), DateTimeKind.Utc)).ToUnixTimeSeconds()
                });
            }
            return list;
        }

        // ---- Whole-store transfer: import, export, canonical comparison ----

        /// <summary>Every character, receipt and match row in this PostgreSQL store, as a JSON-store document.</summary>
        private Document LoadPostgresDocument(PostgresBackend pg)
        {
            try
            {
                using var connection = pg.Database.OpenConnection();
                using var transaction = connection.BeginTransaction(System.Data.IsolationLevel.RepeatableRead);
                var document = LoadPostgresDocument(pg, connection, transaction);
                transaction.Commit();
                return document;
            }
            catch (Exception e) { throw pg.Database.Translate(e); }
        }

        private Document LoadPostgresDocument(PostgresBackend pg, NpgsqlConnection connection, NpgsqlTransaction transaction)
        {
            using var characters = new NpgsqlCommand("SELECT " + CharacterColumns + " FROM mag.characters ORDER BY id", connection, transaction);
            var list = ReadCharacters(characters);
            LoadLoadouts(connection, transaction, list);
            LoadCareer(connection, transaction, list);
            foreach (var character in list) PrepareLoaded(character);
            var accounts = list.ToDictionary(c => c.Id, c => c.Account);
            using var rows = new NpgsqlCommand("SELECT character_id, match_key, experience, fraction, frago_points, finalized, last_reward_at, sheet " +
                "FROM mag.match_progress LEFT JOIN mag.career_sheets USING (character_id, match_key) ORDER BY last_reward_at, character_id, match_key", connection, transaction)
                { CommandTimeout = PostgresCharacterDatabase.MaintenanceCommandTimeoutSeconds };
            var progress = new Dictionary<string, MatchRewardProgress>(StringComparer.Ordinal);
            foreach (var row in ReadProgress(rows, id => accounts[id], includeStatistics: true))
                progress[MatchProgressKey(row.Account, row.CharacterId, row.MatchKey)] = row;
            using var receipts = new NpgsqlCommand("SELECT r.reward_id, c.account, r.character_id, r.match_key, r.kind, r.units, " +
                "r.leadership::text, r.frago, r.outcome::text FROM mag.reward_receipts r JOIN mag.characters c ON c.id = r.character_id " +
                "ORDER BY r.committed_at, r.reward_id", connection, transaction)
                { CommandTimeout = PostgresCharacterDatabase.MaintenanceCommandTimeoutSeconds };
            var receiptMap = new Dictionary<string, RewardReceipt>(StringComparer.Ordinal);
            foreach (var (id, receipt) in ReadReceipts(receipts)) receiptMap[id] = receipt;
            var sanctions = LoadVoiceSanctionRows(connection, transaction, null);
            return new Document { SchemaVersion = 3, Account = "player", DisplayName = "Player", Characters = list,
                RewardReceipts = receiptMap, MatchRewardProgress = progress, VoiceSanctions = sanctions.Count == 0 ? null : sanctions };
        }

        private Document LoadWholeDocument() => _backend is PostgresBackend pg ? LoadPostgresDocument(pg) : ReadDocument();

        private static void RequireNoExtensionData(Document document)
        {
            static bool Has(Dictionary<string, JsonElement> data) => data != null && data.Count > 0;
            string field = Has(document.ExtensionData) ? "document"
                : document.Characters.Any(c => Has(c.ExtensionData)) ? "character"
                : document.Characters.Any(c => c.Loadouts?.Any(l => Has(l.ExtensionData)) == true) ? "loadout"
                : document.RewardReceipts?.Values.Any(r => Has(r.ExtensionData) || Has(r.Snapshot.ExtensionData)) == true ? "reward receipt"
                : document.MatchRewardProgress?.Values.Any(r => Has(r.ExtensionData)) == true ? "match row"
                : document.VoiceSanctions?.Any(s => Has(s.ExtensionData)) == true ? "voice sanction" : null;
            if (field != null)
                throw new InvalidDataException($"The JSON store has fields this build does not know (in a {field}); import refuses to drop them.");
        }

        /// <summary>Recorded in mag.admin_changes by every import that wrote rows.</summary>
        internal const string ImportOperation = "character-store-import";

        /// <summary>
        /// What an import would do, without writing (<c>import --dry-run</c>). The JSON store is read
        /// unlocked with its own validation; unknown fields are refused exactly as by the import.
        /// </summary>
        public CharacterImportPlan PlanImport(LocalCharacterStore source, CharacterImportOptions options = null)
        {
            options ??= new CharacterImportOptions();
            if (_backend is not PostgresBackend pg) throw new InvalidOperationException("Import needs a PostgreSQL target store.");
            if (source?._backend is not JsonBackend) throw new InvalidOperationException("Import needs a JSON source store.");
            var document = source.ReadDocument();
            RequireNoExtensionData(document);
            try
            {
                using var connection = pg.Database.OpenConnection();
                using var transaction = connection.BeginTransaction(System.Data.IsolationLevel.RepeatableRead);
                var plan = Plan(pg, connection, transaction, document, options);
                transaction.Commit();
                return plan;
            }
            catch (Exception e) { throw pg.Database.Translate(e); }
        }

        /// <summary>
        /// Imports a JSON store into this PostgreSQL store, in one transaction (<c>import</c>). The JSON file
        /// is read with its own validation and stays locked, so no JSON writer can run meanwhile. Idempotent:
        /// an empty database is filled; one that already holds exactly the JSON contents is left untouched; one
        /// that differs is refused unless <see cref="CharacterImportOptions.Replace"/>, which replaces its rows
        /// only if nothing was written since the last import (or with
        /// <see cref="CharacterImportOptions.DiscardPostgresChanges"/>). Each write records its counts and
        /// digest, never player data, in mag.admin_changes.
        /// </summary>
        public CharacterImportResult ImportFrom(LocalCharacterStore source, CharacterImportOptions options = null)
        {
            options ??= new CharacterImportOptions();
            if (_backend is not PostgresBackend pg) throw new InvalidOperationException("Import needs a PostgreSQL target store.");
            if (source?._backend is not JsonBackend) throw new InvalidOperationException("Import needs a JSON source store.");
            using var session = source._backend.Open(new StoreScope(null, CreateDirectory: false));
            var document = session.Document;
            RequireNoExtensionData(document);
            DateTime now = Clock().UtcDateTime;
            CharacterImportPlan plan;
            try
            {
                using var connection = pg.Database.OpenConnection();
                using var transaction = connection.BeginTransaction();
                // Blocks character writes and statistics' key-share lock until commit;
                // readers, including the comparison below, continue.
                using (var exclusive = new NpgsqlCommand("LOCK TABLE mag.characters IN EXCLUSIVE MODE", connection, transaction)
                    { CommandTimeout = PostgresCharacterDatabase.MaintenanceCommandTimeoutSeconds })
                    exclusive.ExecuteNonQuery();
                plan = Plan(pg, connection, transaction, document, options);
                switch (plan.Action)
                {
                    case CharacterImportAction.Unchanged:
                        transaction.Commit();
                        return new CharacterImportResult(plan, Summarize());
                    case CharacterImportAction.Refused:
                        throw new InvalidDataException(plan.Reason);
                    case CharacterImportAction.Replace:
                        using (var clear = new NpgsqlCommand("DELETE FROM mag.characters", connection, transaction)
                            { CommandTimeout = PostgresCharacterDatabase.MaintenanceCommandTimeoutSeconds })
                            clear.ExecuteNonQuery(); // loadouts, match rows, receipts and history cascade
                        using (var sanctions = new NpgsqlCommand("DELETE FROM mag.voice_sanctions", connection, transaction))
                            sanctions.ExecuteNonQuery(); // per account, so no longer cascaded from a character
                        break;
                }
                foreach (var character in document.Characters)
                {
                    if (document.SchemaVersion == 3) { character.Experience ??= 0; character.Level ??= 1; }
                    WriteCharacter(connection, transaction, character, insert: true);
                    if (character.Career != null) WriteCareer(connection, transaction, character.Id, character.Career, null, null);
                }
                var receipts = document.RewardReceipts ?? new Dictionary<string, RewardReceipt>();
                foreach (var row in (document.MatchRewardProgress ?? new Dictionary<string, MatchRewardProgress>()).Values)
                {
                    string resultKind = receipts.Values.Where(r => r.CharacterId == row.CharacterId && r.MatchKey == row.MatchKey &&
                        MagProgressionCatalog.IsFinalRewardKind(r.Kind)).Select(r => r.Kind).LastOrDefault();
                    DateTime rewarded = row.LastRewardAt is long seconds ? DateTimeOffset.FromUnixTimeSeconds(seconds).UtcDateTime : now;
                    using var insert = new NpgsqlCommand("INSERT INTO mag.match_progress (character_id, match_key, experience, fraction, frago_points, " +
                        "finalized, result_kind, first_reward_at, last_reward_at) VALUES (@character, @match, @experience, @fraction, @frago, " +
                        "@finalized, @result, @rewarded, @rewarded)", connection, transaction);
                    AddProgress(insert, row, resultKind, rewarded);
                    insert.ExecuteNonQuery();
                    if (row.CareerSheet != null) WriteCareer(connection, transaction, row.CharacterId, null, row.MatchKey, row.CareerSheet);
                }
                foreach (var (id, receipt) in receipts)
                    if (!InsertReceipt(connection, transaction, id, receipt, now))
                        throw new InvalidDataException("Duplicate reward receipt in the JSON store.");
                foreach (var sanction in document.VoiceSanctions ?? new List<StoredVoiceSanction>())
                    InsertVoiceSanction(connection, transaction, sanction);
                using (var sequence = new NpgsqlCommand(document.Characters.Count > 0
                    ? "SELECT setval('mag.character_ids', @max)" : "SELECT setval('mag.character_ids', 1, false)", connection, transaction))
                {
                    if (document.Characters.Count > 0)
                        sequence.Parameters.Add(Typed("max", NpgsqlDbType.Bigint, (long)document.Characters.Max(c => c.Id)));
                    sequence.ExecuteScalar();
                }
                using (var audit = new NpgsqlCommand("INSERT INTO mag.admin_changes (operation, account, before, after) " +
                    "VALUES (@operation, '*', @before, @after)", connection, transaction))
                {
                    audit.Parameters.Add(Text("operation", ImportOperation));
                    audit.Parameters.Add(Typed("before", NpgsqlDbType.Jsonb, JsonSerializer.Serialize(plan.Target ?? new CharacterStoreSummary(0, 0, 0, null), JsonOptions)));
                    audit.Parameters.Add(Typed("after", NpgsqlDbType.Jsonb, JsonSerializer.Serialize(plan.Source, JsonOptions)));
                    audit.ExecuteNonQuery();
                }
                transaction.Commit();
            }
            catch (Exception e) { throw pg.Database.Translate(e); }
            return new CharacterImportResult(plan, Summarize());
        }

        private CharacterImportPlan Plan(PostgresBackend pg, NpgsqlConnection connection, NpgsqlTransaction transaction, Document source,
            CharacterImportOptions options)
        {
            var sourceSummary = Summarize(source);
            long Count(string sql)
            {
                using var command = new NpgsqlCommand(sql, connection, transaction) { CommandTimeout = PostgresCharacterDatabase.MaintenanceCommandTimeoutSeconds };
                return (long)command.ExecuteScalar();
            }
            DateTime? importedAt = null; long importId = 0;
            using (var marker = new NpgsqlCommand("SELECT id, at FROM mag.admin_changes WHERE operation = @operation ORDER BY id DESC LIMIT 1",
                connection, transaction))
            {
                marker.Parameters.Add(Text("operation", ImportOperation));
                using var reader = marker.ExecuteReader();
                if (reader.Read()) { importId = reader.GetInt64(0); importedAt = DateTime.SpecifyKind(reader.GetDateTime(1), DateTimeKind.Utc); }
            }
            // Since slots, a sanction can outlive its account's characters, so empty means neither.
            if (Count("SELECT (SELECT count(*) FROM mag.characters) + (SELECT count(*) FROM mag.voice_sanctions)") == 0)
                return new CharacterImportPlan(sourceSummary, null, CharacterImportAction.Import, importedAt, false, 0, null);
            // The target's own rows, read in this transaction: after the lock taken by an import, nothing can change them.
            var target = LoadPostgresDocument(pg, connection, transaction);
            var targetSummary = Summarize(target);
            var differences = CompareCanonical(Canonical(target), Canonical(source), "postgres", "json");
            if (differences.Count == 0)
                return new CharacterImportPlan(sourceSummary, targetSummary, CharacterImportAction.Unchanged, importedAt, false, 0, null);
            // Statistics have their own timestamp. XP updates the character revision,
            // retention writes history, and operator changes are audited.
            bool changed = importedAt == null;
            if (!changed)
                using (var since = new NpgsqlCommand(
                    "SELECT (SELECT count(*) FROM mag.characters WHERE revision > 1 OR created_at > @at OR updated_at > @at) + " +
                    "(SELECT count(*) FROM mag.career_totals WHERE updated_at > @at) + " +
                    "(SELECT count(*) FROM mag.match_history) + (SELECT count(*) FROM mag.admin_changes WHERE id > @marker)", connection, transaction)
                    { CommandTimeout = PostgresCharacterDatabase.MaintenanceCommandTimeoutSeconds })
                {
                    since.Parameters.Add(Typed("at", NpgsqlDbType.TimestampTz, importedAt.Value));
                    since.Parameters.Add(Typed("marker", NpgsqlDbType.Bigint, importId));
                    changed = (long)since.ExecuteScalar() > 0;
                }
            string reason;
            if (!options.Replace)
                reason = $"The PostgreSQL character store is not empty and differs from the JSON store ({differences.Count} difference(s)); " +
                    "import refuses to merge. Pass --replace to replace its rows with the JSON store.";
            else if (changed && !options.DiscardPostgresChanges)
                reason = importedAt == null
                    ? "The PostgreSQL character store was not filled by an import; --replace refuses to discard it. " +
                      "Export it first, then add --discard-postgres-changes."
                    : "The PostgreSQL character store has changes made after its last import (the server has used it); " +
                      "--replace refuses to discard them. Export it first, then add --discard-postgres-changes.";
            else
                return new CharacterImportPlan(sourceSummary, targetSummary, CharacterImportAction.Replace, importedAt, changed, differences.Count, null);
            return new CharacterImportPlan(sourceSummary, targetSummary, CharacterImportAction.Refused, importedAt, changed, differences.Count, reason);
        }

        /// <summary>
        /// Writes this PostgreSQL store to a JSON store (the rollback path) through the JSON store's own
        /// commit, from one consistent read. PostgreSQL keeps more settled history than the JSON store, so
        /// the export keeps all of it that fits the JSON store's hard bounds (bytes, receipts and match rows)
        /// and leaves out only the least recently rewarded settled rows beyond them; it does not compact to
        /// the live store's smaller target. Rows the JSON store still needs are never left out: if they do not
        /// fit, the export fails. The written file is then read back with the JSON store's own validation,
        /// as a rollback would read it, and compared with what was read from PostgreSQL (see
        /// <see cref="CharacterExportComparison"/>). An existing file is replaced only with
        /// <paramref name="replace"/>, and is first kept beside it with a timestamp.
        /// </summary>
        public CharacterExportResult ExportTo(LocalCharacterStore target, bool replace)
        {
            if (_backend is not PostgresBackend pg) throw new InvalidOperationException("Export needs a PostgreSQL source store.");
            if (target?._backend is not JsonBackend) throw new InvalidOperationException("Export needs a JSON target store.");
            var document = LoadPostgresDocument(pg);
            if (document.Characters.Count > 128) throw new InvalidDataException("The JSON store holds at most 128 characters.");
            // The commit compacts the document it writes; keep what was read for the comparison.
            var read = new Document { SchemaVersion = document.SchemaVersion, Account = document.Account, DisplayName = document.DisplayName,
                Characters = document.Characters, VoiceSanctions = document.VoiceSanctions,
                RewardReceipts = new Dictionary<string, RewardReceipt>(document.RewardReceipts, StringComparer.Ordinal),
                MatchRewardProgress = new Dictionary<string, MatchRewardProgress>(document.MatchRewardProgress, StringComparer.Ordinal) };
            var source = Summarize(read);
            string path = target.ValidPath();
            Directory.CreateDirectory(Path.GetDirectoryName(path));
            Document written;
            using (var session = target._backend.Open(new StoreScope(null)))
            {
                if (File.Exists(path))
                {
                    if (!replace) throw new IOException("The JSON store already exists; pass --replace to keep a copy and replace it.");
                    File.Copy(path, path + ".before-export-" + target.Clock().UtcDateTime.ToString("yyyyMMddTHHmmssZ"), false);
                }
                target.Commit(path, document.Characters, document, keepHistoryToBound: true);
                written = target.ReadDocument();
            }
            return new CharacterExportResult(source, Summarize(written), CompareExport(read, written, target.ExpiredBefore()));
        }

        /// <summary>
        /// Compares this PostgreSQL store with a JSON store written by <see cref="ExportTo"/> (<c>verify
        /// --as-export</c>): exactly, except for settled history beyond the JSON store's bound. Writes made
        /// to PostgreSQL after the export show up as differences.
        /// </summary>
        public CharacterExportComparison CompareExport(LocalCharacterStore exported)
        {
            if (_backend is not PostgresBackend) throw new InvalidOperationException("Export verification needs a PostgreSQL store.");
            if (exported?._backend is not JsonBackend) throw new InvalidOperationException("Export verification needs a JSON store.");
            var copy = exported.ReadDocument();
            return CompareExport(LoadWholeDocument(), copy, exported.ExpiredBefore());
        }

        /// <summary>Rows last rewarded before this Unix time are abandoned (see IsCompactable).</summary>
        private long ExpiredBefore() => Clock().ToUnixTimeSeconds() - (long)OpenMatchRowTtl.TotalSeconds;

        private static CharacterExportComparison CompareExport(Document source, Document copy, long expiredBefore)
        {
            var copyRows = copy.MatchRewardProgress ?? new Dictionary<string, MatchRewardProgress>();
            var copyReceipts = copy.RewardReceipts ?? new Dictionary<string, RewardReceipt>();
            // Compaction drops whole settled rows with their receipts; anything else missing is a difference.
            var trimmedRows = (source.MatchRewardProgress ?? new Dictionary<string, MatchRewardProgress>())
                .Where(e => !copyRows.ContainsKey(e.Key) && IsCompactable(e.Value, expiredBefore)).Select(e => e.Key)
                .ToHashSet(StringComparer.Ordinal);
            var trimmedReceipts = (source.RewardReceipts ?? new Dictionary<string, RewardReceipt>())
                .Where(e => !copyReceipts.ContainsKey(e.Key) && trimmedRows.Contains(MatchProgressKey(e.Value.Account, e.Value.CharacterId, e.Value.MatchKey)))
                .Select(e => e.Key).ToList();
            var expected = Canonical(source);
            foreach (var row in trimmedRows) expected.Remove("match " + row);
            foreach (var id in trimmedReceipts) expected.Remove("receipt " + id);
            return new CharacterExportComparison(CompareCanonical(expected, Canonical(copy), "postgres", "json"), trimmedRows.Count, trimmedReceipts.Count);
        }

        /// <summary>Counts and a digest of the canonical contents (see <see cref="CompareWith"/>).</summary>
        public CharacterStoreSummary Summarize() => Summarize(LoadWholeDocument());

        private static CharacterStoreSummary Summarize(Document document)
        {
            var canonical = Canonical(document);
            using var hash = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
            foreach (var (key, value) in canonical) hash.AppendData(Encoding.UTF8.GetBytes(key + "\t" + value.ToJsonString() + "\n"));
            return new CharacterStoreSummary(document.Characters.Count, document.RewardReceipts?.Count ?? 0,
                document.MatchRewardProgress?.Count ?? 0, Convert.ToHexString(hash.GetHashAndReset()).ToLowerInvariant()[..16],
                document.VoiceSanctions?.Count ?? 0);
        }

        /// <summary>
        /// Differences between two stores' canonical contents, by record and field name (never values).
        /// Characters are compared with unset XP and level read as 0 and 1, as every reader does; match rows
        /// without their dates, which only PostgreSQL keeps exactly. Empty means the stores agree.
        /// </summary>
        public IReadOnlyList<string> CompareWith(LocalCharacterStore other)
            => CompareCanonical(Canonical(LoadWholeDocument()), Canonical(other.LoadWholeDocument()), BackendName, other.BackendName);

        private static IReadOnlyList<string> CompareCanonical(SortedDictionary<string, JsonObject> mine, SortedDictionary<string, JsonObject> theirs,
            string myName, string theirName)
        {
            var differences = new List<string>();
            foreach (var key in mine.Keys.Union(theirs.Keys).OrderBy(k => k, StringComparer.Ordinal))
            {
                if (!mine.TryGetValue(key, out var a)) { differences.Add($"{key}: only in the {theirName} store"); continue; }
                if (!theirs.TryGetValue(key, out var b)) { differences.Add($"{key}: only in the {myName} store"); continue; }
                var fields = a.Select(e => e.Key).Union(b.Select(e => e.Key))
                    .Where(name => !JsonNode.DeepEquals(a[name], b[name])).OrderBy(n => n, StringComparer.Ordinal).ToArray();
                if (fields.Length > 0) differences.Add($"{key}: {string.Join(", ", fields)} differ");
            }
            return differences;
        }

        private static SortedDictionary<string, JsonObject> Canonical(Document document)
        {
            var result = new SortedDictionary<string, JsonObject>(StringComparer.Ordinal);
            foreach (var character in document.Characters)
            {
                // Insert omitted defaults in declaration order before hashing.
                // Appending them after the other fields changes a JSON export's digest.
                var node = JsonSerializer.SerializeToNode(character.WithProgressionDefaults(), JsonOptions).AsObject();
                // A live slot-0 character keeps the key it had when accounts had one character, so a
                // store's digest does not change with the slot migration.
                result["character " + character.Account + (character.Slot == 0 && !character.Deleted ? "" :
                    " #" + character.Id.ToString(System.Globalization.CultureInfo.InvariantCulture))] = node;
            }
            foreach (var (id, receipt) in document.RewardReceipts ?? new Dictionary<string, RewardReceipt>())
                result["receipt " + id] = JsonSerializer.SerializeToNode(receipt, JsonOptions).AsObject();
            foreach (var (key, row) in document.MatchRewardProgress ?? new Dictionary<string, MatchRewardProgress>())
            {
                var node = JsonSerializer.SerializeToNode(row, JsonOptions).AsObject();
                node.Remove("lastRewardAt");
                node.Remove("careerAdmission"); // Local JSON compaction clock.
                result["match " + key] = node;
            }
            foreach (var sanction in document.VoiceSanctions ?? new List<StoredVoiceSanction>())
                result["voice " + sanction.Account + " " + sanction.Kind] = JsonSerializer.SerializeToNode(sanction, JsonOptions).AsObject();
            return result;
        }
    }
}
