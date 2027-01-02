using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json.Serialization;
using System.Threading;
using System.Threading.Tasks;
using RT.Models.MAG;

namespace Server.Medius
{
    // Absolute positive counters. Weapon triples are kills, shots and hits
    // indexed by the admitted inventory item, never by the DME player slot.
    public sealed record GameplayStatistics(byte Mode, SortedDictionary<byte, int> Values,
        [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] SortedDictionary<ushort, int[]> Weapons = null)
    {
        internal static bool Counter(byte id) => id is >= 2 and <= 137 and not 3 and not 32;
        internal bool Valid => Mode <= 4 && Values != null && (Values.Count > 0 || Weapons?.Count > 0) &&
            Values.All(p => Counter(p.Key) && p.Value > 0) &&
            (Weapons == null || Weapons.Count <= 128 && Weapons.All(p => p.Key < 4096 &&
                p.Value is { Length: 3 } && p.Value.All(n => n >= 0) && p.Value.Any(n => n > 0)));
    }

    public sealed class CareerTotals
    {
        public SortedDictionary<byte, SortedDictionary<byte, long>> Modes { get; set; } = new();
        public SortedDictionary<ushort, long[]> Weapons { get; set; } = new();
        internal bool Valid => Modes != null && Modes.All(m => m.Key <= 4 && m.Value != null &&
            m.Value.All(p => GameplayStatistics.Counter(p.Key) && p.Value > 0)) &&
            Weapons != null && Weapons.All(p => p.Key < 4096 && p.Value is { Length: 3 } && p.Value.All(n => n >= 0));

        internal bool Advance(GameplayStatistics previous, GameplayStatistics current)
        {
            bool changed = false;
            if (!Modes.TryGetValue(current.Mode, out var totals)) Modes.Add(current.Mode, totals = new());
            foreach (var (id, value) in current.Values)
            {
                int old = previous.Values.GetValueOrDefault(id);
                if (value <= old) continue;
                long prior = totals.GetValueOrDefault(id);
                totals[id] = id == 19 ? Math.Max(prior, value) : checked(prior + (value - old));
                previous.Values[id] = value;
                changed = true;
            }
            if (current.Weapons != null)
                foreach (var (item, values) in current.Weapons)
                {
                    if (!previous.Weapons.TryGetValue(item, out var old)) previous.Weapons.Add(item, old = new int[3]);
                    if (!Weapons.TryGetValue(item, out var total)) Weapons.Add(item, total = new long[3]);
                    for (int i = 0; i < 3; i++)
                    {
                        if (values[i] <= old[i]) continue;
                        total[i] = checked(total[i] + (values[i] - old[i]));
                        old[i] = values[i];
                        changed = true;
                    }
                }
            return changed;
        }
    }

    public sealed partial class StoredCharacter
    {
        [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
        public CareerTotals Career { get; set; }
        [JsonIgnore]
        public Dictionary<byte, long> CareerStatistics => Career?.Modes.Values.SelectMany(m => m)
            .GroupBy(p => p.Key).ToDictionary(g => g.Key, g => g.Key == 19 ? g.Max(p => p.Value) : g.Sum(p => p.Value));
        [JsonIgnore]
        public Dictionary<string, Dictionary<byte, long>> CareerByMode => Career?.Modes
            .ToDictionary(m => $"{m.Key}/{Faction}", m => new Dictionary<byte, long>(m.Value));
    }

    public sealed partial class LocalCharacterStore
    {
        public bool CareerStatisticsEnabled { get; set; }
        // The JSON backend has synchronous file IO. Keep it off lobby threads
        // and bound even reads which outlive their HTTP deadline.
        readonly SemaphoreSlim _fileReads = new(2);
        internal async Task<StoredCharacter> ReadCareerAsync(string account, uint id, bool includeLoadouts, CancellationToken cancel)
        {
            if (!CareerStatisticsEnabled) return null;
            if (_backend is PostgresBackend pg) return await ReadPostgresCareerAsync(pg, account, id, includeLoadouts, cancel);
            await _fileReads.WaitAsync(cancel);
            try
            {
                return await Task.Factory.StartNew(() => ReadDocument(requireExisting: true).Characters
                    .SingleOrDefault(c => c.Account == account && c.Id == id), cancel,
                    TaskCreationOptions.LongRunning, TaskScheduler.Default);
            }
            finally { _fileReads.Release(); }
        }

        internal const string PrunedStatistics = "statistics-match-pruned";
        static ProgressionRewardOutcome StatisticsError(string reason) => new() { Result = MagNetResult.Error, Reason = reason };

        static ProgressionRewardOutcome MergeStatistics(CareerTotals totals, ref GameplayStatistics previous, GameplayStatistics sheet)
        {
            previous ??= new(sheet.Mode, new());
            if (previous.Mode != sheet.Mode) return StatisticsError("statistics-mode-conflict");
            if (sheet.Weapons != null && previous.Weapons == null) previous = previous with { Weapons = new() };
            bool changed = totals.Advance(previous, sheet);
            return new ProgressionRewardOutcome { Result = MagNetResult.Success, Reason = "statistics-committed",
                Level = 1, PreviousLevel = 1, Duplicate = !changed };
        }

        static void RecordPrunedSheet(Document document, MatchRewardProgress expired)
        {
            if (expired.CareerSheet == null) return;
            var floor = document.CareerPrunedThrough ??= new();
            floor[expired.CharacterId] = Math.Max(floor.GetValueOrDefault(expired.CharacterId), expired.CareerAdmission);
        }

        // A stats-only round never gets an XP finalizer. Keep a short replay
        // window even for early departures. Never evict a row holding XP here.
        static void TrimStatisticsOnly(Document document, MatchRewardProgress current)
        {
            var history = document.MatchRewardProgress.Where(p => p.Value.CharacterId == current.CharacterId &&
                p.Value.CareerSheet != null && p.Value != current && !p.Value.Finalized)
                .OrderByDescending(p => p.Value.CareerAdmission).ThenByDescending(p => p.Value.LastRewardAt)
                .ToList();
            if (history.Count < RetainedFinalizedMatchRows) return;
            var earned = document.RewardReceipts?.Values.Where(r => r.CharacterId == current.CharacterId)
                .Select(r => r.MatchKey).ToHashSet(StringComparer.Ordinal) ?? new();
            foreach (var (key, row) in history.Where(p => !earned.Contains(p.Value.MatchKey)).Skip(RetainedFinalizedMatchRows - 1))
            {
                RecordPrunedSheet(document, row);
                document.MatchRewardProgress.Remove(key);
            }
        }

        public ProgressionRewardOutcome ApplyStatistics(string account, uint characterId, string matchKey, GameplayStatistics sheet,
            long admittedAt = 0)
        {
            if (!CareerStatisticsEnabled || !MagDevelopmentAccountPolicy.ValidAccount(account) || characterId == 0 ||
                !ValidRewardKey(matchKey) || sheet?.Valid != true) return StatisticsError("invalid-career-statistics");
            if (_backend is PostgresBackend pg)
                return Retrying(() => ApplyPostgresStatistics(pg, account, characterId, matchKey, sheet));

            // Require a real document under the same lease as the merge.
            // A missing file cannot establish a permanent ownership refusal.
            using var session = new JsonSession(this, createDirectory: false, requireExisting: true);
            var document = session.Document;
            var character = document.Characters.SingleOrDefault(c => c.Account == account && c.Id == characterId);
            if (character == null) return StatisticsError("character-not-owned");
            document.SchemaVersion = 3;
            document.MatchRewardProgress ??= new();
            string key = MatchProgressKey(account, characterId, matchKey);
            document.MatchRewardProgress.TryGetValue(key, out var row);
            // An evicted sheet cannot be opened again by a delayed admission.
            if (row?.CareerSheet == null && document.CareerPrunedThrough?.GetValueOrDefault(characterId, -1) >= admittedAt)
                return StatisticsError(PrunedStatistics);
            row ??= new MatchRewardProgress { Account = account, CharacterId = characterId, MatchKey = matchKey };
            var previous = row.CareerSheet;
            var result = MergeStatistics(character.Career ??= new(), ref previous, sheet);
            if (result.Result == MagNetResult.Success && !result.Duplicate)
            {
                row.CareerAdmission = Math.Max(row.CareerAdmission, admittedAt);
                row.CareerSheet = previous;
                row.LastRewardAt = Clock().ToUnixTimeSeconds();
                document.MatchRewardProgress[key] = row;
                TrimStatisticsOnly(document, row);
                session.Commit(key);
            }
            return result;
        }
    }
}
