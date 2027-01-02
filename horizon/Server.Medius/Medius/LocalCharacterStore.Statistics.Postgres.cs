using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using Npgsql;
using NpgsqlTypes;

namespace Server.Medius
{
    public sealed partial class LocalCharacterStore
    {
        async Task<StoredCharacter> ReadPostgresCareerAsync(PostgresBackend pg, string account, uint id, bool includeLoadouts, CancellationToken cancel)
        {
            try
            {
                await using var connection = await pg.Database.OpenStatisticsConnectionAsync(cancel);
                await using var command = new NpgsqlCommand("SELECT " + CharacterColumns +
                    ", totals FROM mag.characters LEFT JOIN mag.career_totals ON character_id = id " +
                    "WHERE account = @account AND id = @id AND deleted_at IS NULL", connection);
                command.Parameters.Add(Text("account", account));
                command.Parameters.Add(Typed("id", NpgsqlDbType.Bigint, (long)id));
                StoredCharacter character;
                await using (var reader = await command.ExecuteReaderAsync(cancel))
                {
                    if (!await reader.ReadAsync(cancel)) return null;
                    character = ReadCharacterRow(reader);
                    character.Career = ReadStatistics<CareerTotals>(reader, "totals");
                }
                // Preserve the full StoredCharacter contract for the optional awards callback.
                if (includeLoadouts)
                {
                    command.CommandText = "SELECT character_id, slot, update_id, items FROM mag.character_loadouts WHERE character_id = @id";
                    await using var kits = await command.ExecuteReaderAsync(cancel);
                    while (await kits.ReadAsync(cancel))
                    {
                        character.Loadouts ??= new StoredLoadout[5];
                        character.Loadouts[kits.GetInt16(1)] = ReadLoadoutRow(kits);
                    }
                    if (character.Loadouts?.Any(k => k == null) == true)
                        throw new InvalidDataException("Character-store loadout rows are incomplete.");
                }
                PrepareLoaded(character);
                return character;
            }
            catch (Exception error) { throw pg.Database.TranslateFailure(error, statistics: true); }
        }

        // Serialize only statistics writers for this character. KEY SHARE keeps
        // prune from racing the merge and allows XP's non-key updates through.
        private ProgressionRewardOutcome ApplyPostgresStatistics(PostgresBackend pg, string account, uint id,
            string match, GameplayStatistics sheet)
        {
            try
            {
                using var connection = pg.Database.OpenStatisticsConnection();
                // Someone without XP still needs a retention row. Commit only
                // that empty placeholder separately so an XP upsert never waits
                // on a stalled first statistics write for the same key.
                using (var open = new NpgsqlCommand("""
                    INSERT INTO mag.match_progress (character_id,match_key,experience,fraction,first_reward_at,last_reward_at)
                    SELECT id,@match,0,0,now(),now() FROM mag.characters
                    WHERE id=@id AND account=@account
                      AND NOT EXISTS (SELECT FROM mag.match_progress WHERE character_id=@id AND match_key=@match)
                      AND NOT EXISTS (SELECT FROM mag.match_history WHERE character_id=@id AND match_key=@match)
                    ON CONFLICT DO NOTHING
                    """, connection))
                {
                    open.Parameters.Add(Typed("id", NpgsqlDbType.Bigint, (long)id));
                    open.Parameters.Add(Text("account", account));
                    open.Parameters.Add(Text("match", match));
                    open.ExecuteNonQuery();
                }
                using var tx = connection.BeginTransaction();
                NpgsqlCommand Command(string sql)
                {
                    var cmd = new NpgsqlCommand(sql, connection, tx);
                    cmd.Parameters.Add(Typed("id", NpgsqlDbType.Bigint, (long)id));
                    cmd.Parameters.Add(Text("match", match));
                    return cmd;
                }
                using (var owner = Command("SELECT pg_advisory_xact_lock(564224::bigint << 32 | id) FROM mag.characters WHERE id=@id AND account=@account FOR KEY SHARE"))
                {
                    owner.Parameters.Add(Text("account", account));
                    using var r = owner.ExecuteReader();
                    if (!r.Read()) return StatisticsError("character-not-owned");
                }
                // A concurrent prune can win the lock. Recheck history in
                // a fresh statement after locking the match.
                using (var hold = Command("SELECT 1 FROM mag.match_progress WHERE character_id=@id AND match_key=@match FOR KEY SHARE"))
                    if (hold.ExecuteScalar() == null) return StatisticsError(PrunedStatistics);
                CareerTotals totals;
                GameplayStatistics previous;
                using (var read = Command("""
                    SELECT (SELECT totals FROM mag.career_totals WHERE character_id=@id) AS totals,
                           (SELECT sheet FROM mag.career_sheets WHERE character_id=@id AND match_key=@match) AS sheet
                    WHERE NOT EXISTS (SELECT FROM mag.match_history WHERE character_id=@id AND match_key=@match)
                    """))
                using (var reader = read.ExecuteReader())
                {
                    if (!reader.Read()) return StatisticsError(PrunedStatistics);
                    totals = ReadStatistics<CareerTotals>(reader, "totals") ?? new();
                    previous = ReadStatistics<GameplayStatistics>(reader, "sheet");
                    if (!totals.Valid || previous?.Valid == false) throw new InvalidDataException("Invalid career row.");
                }
                var result = MergeStatistics(totals, ref previous, sheet);
                if (result.Result == RT.Models.MAG.MagNetResult.Success && !result.Duplicate)
                {
                    WriteCareer(connection, tx, id, totals, match, previous);
                    tx.Commit();
                }
                return result;
            }
            catch (Exception error) { throw pg.Database.TranslateFailure(error, statistics: true); }
        }

        static T ReadStatistics<T>(NpgsqlDataReader reader, string column) where T : class
        {
            int index = reader.GetOrdinal(column);
            return reader.IsDBNull(index) ? null : JsonSerializer.Deserialize<T>(reader.GetString(index), JsonOptions)
                ?? throw new InvalidDataException("Empty career data.");
        }

        static void WriteCareer(NpgsqlConnection connection, NpgsqlTransaction tx, uint id,
            CareerTotals totals, string match, GameplayStatistics sheet)
        {
            using var command = new NpgsqlCommand { Connection = connection, Transaction = tx };
            command.Parameters.Add(Typed("id", NpgsqlDbType.Bigint, (long)id));
            if (totals != null)
            {
                command.CommandText = "INSERT INTO mag.career_totals (character_id,totals) VALUES (@id,@totals) " +
                    "ON CONFLICT (character_id) DO UPDATE SET totals=EXCLUDED.totals,updated_at=now();";
                command.Parameters.Add(Typed("totals", NpgsqlDbType.Jsonb, JsonSerializer.Serialize(totals, JsonOptions)));
            }
            if (sheet != null)
            {
                command.CommandText += "INSERT INTO mag.career_sheets (character_id,match_key,sheet) VALUES (@id,@match,@sheet) " +
                    "ON CONFLICT (character_id,match_key) DO UPDATE SET sheet=EXCLUDED.sheet";
                command.Parameters.Add(Text("match", match));
                command.Parameters.Add(Typed("sheet", NpgsqlDbType.Jsonb, JsonSerializer.Serialize(sheet, JsonOptions)));
            }
            command.ExecuteNonQuery();
        }

        internal void LoadCareerForDisplay(StoredCharacter character)
        {
            if (!CareerStatisticsEnabled || _backend is not PostgresBackend pg) return;
            try
            {
                using var connection = pg.Database.OpenStatisticsConnection();
                LoadCareer(connection, null, new() { character });
                if (character.Career?.Valid == false) throw new InvalidDataException("Invalid career row.");
            }
            catch (Exception error) { throw pg.Database.TranslateFailure(error, statistics: true); }
        }

        static void LoadCareer(NpgsqlConnection connection, NpgsqlTransaction tx, List<StoredCharacter> characters)
        {
            if (characters.Count == 0) return;
            var byId = characters.ToDictionary(c => (long)c.Id);
            using var select = new NpgsqlCommand("SELECT character_id, totals FROM mag.career_totals WHERE character_id=ANY(@ids)", connection, tx);
            select.Parameters.AddWithValue("ids", byId.Keys.ToArray());
            using var reader = select.ExecuteReader();
            while (reader.Read())
                byId[reader.GetInt64(reader.GetOrdinal("character_id"))].Career = ReadStatistics<CareerTotals>(reader, "totals");
        }
    }
}
