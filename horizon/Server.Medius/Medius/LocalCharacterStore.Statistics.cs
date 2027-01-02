using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json.Serialization;
using RT.Models.MAG;

namespace Server.Medius
{
    // One sparse, absolute 1793 sheet per authenticated character and reward match.
    // Never use the (reusable) DME player index as a career identity.
    public sealed record GameplayStatistics(byte Mode, SortedDictionary<byte, int> Values)
    {
        internal bool Valid => Mode <= 4 && Values is { Count: > 0 and <= 137 } &&
            Values.All(pair => pair.Value > 0 && pair.Key is >= 2 and <= 137 and not 3 and not 32);
    }

    public sealed partial class StoredCharacter
    {
        // These are also the replay watermarks. XP receipt compaction must never
        // drop them. Character exports and administrative backups include them.
        [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]
        public Dictionary<string, GameplayStatistics> CareerMatches { get; set; }

        private static Dictionary<byte, long> Total(IEnumerable<GameplayStatistics> matches)
        {
            var result = new Dictionary<byte, long>();
            foreach (var match in matches)
                foreach (var (id, value) in match.Values)
                {
                    long prior = result.GetValueOrDefault(id);
                    result[id] = id == 19 ? Math.Max(prior, value) : prior + value;
                }
            return result;
        }

        [JsonIgnore]
        public Dictionary<byte, long> CareerStatistics => CareerMatches == null ? null : Total(CareerMatches.Values);
        [JsonIgnore]
        public Dictionary<string, Dictionary<byte, long>> CareerByMode => CareerMatches?.Values
            .GroupBy(match => match.Mode).ToDictionary(group => $"{group.Key}/{Faction}", group => Total(group));
    }

    public sealed partial class LocalCharacterStore
    {
        internal StoredCharacter ReadPublicCharacter(uint id) => _backend is PostgresBackend postgres
            ? postgres.ReadPublicCharacter(id) : ReadAll().SingleOrDefault(c => c.Id == id && !c.Deleted);

        public bool CareerStatisticsEnabled { get; set; }

        public ProgressionRewardOutcome ApplyStatistics(string account, uint characterId, string matchKey, GameplayStatistics sheet) =>
            Retrying(() => ApplyStatisticsOnce(account, characterId, matchKey, sheet));

        private ProgressionRewardOutcome ApplyStatisticsOnce(string account, uint characterId, string matchKey, GameplayStatistics sheet)
        {
            static ProgressionRewardOutcome Deny(string reason) => new() { Result = MagNetResult.Error, Reason = reason };
            if (!CareerStatisticsEnabled || !MagDevelopmentAccountPolicy.ValidAccount(account) || characterId == 0 ||
                !ValidRewardKey(matchKey) || sheet?.Valid != true) return Deny("invalid-career-statistics");
            using var session = _backend.Open(new StoreScope(account, characterId));
            var character = session.Document.Characters.SingleOrDefault(c => c.Account == account && c.Id == characterId);
            if (character == null) return Deny("character-not-owned");
            character.CareerMatches ??= new();
            if (!character.CareerMatches.TryGetValue(matchKey, out var row))
                character.CareerMatches.Add(matchKey, row = new(sheet.Mode, new()));
            if (row.Mode != sheet.Mode) return Deny("statistics-mode-conflict");
            bool changed = false;
            foreach (var (id, value) in sheet.Values)
                if (value > row.Values.GetValueOrDefault(id))
                {
                    row.Values[id] = value;
                    changed = true;
                }
            if (changed) session.Commit();
            // This ACK only retires the statistics envelope, never changes progression.
            return new ProgressionRewardOutcome { Result = MagNetResult.Success, Reason = "statistics-committed",
                Level = 1, PreviousLevel = 1, Duplicate = !changed };
        }
    }
}
