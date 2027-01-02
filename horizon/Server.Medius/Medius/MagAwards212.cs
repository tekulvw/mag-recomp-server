using System;
using System.Buffers.Binary;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace Server.Medius
{
    /// <summary>Only the negotiated 1793 worker can attach this to a final reward.</summary>
    [JsonUnmappedMemberHandling(JsonUnmappedMemberHandling.Disallow)]
    public sealed class GameplayAwards212
    {
        [JsonRequired] public int[] Ribbons { get; init; }
        [JsonRequired] public int[] Medals { get; init; }
        [JsonRequired] public int Xp { get; init; }
        [JsonRequired] public uint Cash { get; init; }
        [JsonRequired] public SortedDictionary<byte, int> Progress { get; init; }

        static bool Slots(int[] ids) => ids != null && ids.Length <= 128 &&
            ids.All(i => i is >= 0 and < 128) && ids.Distinct().Count() == ids.Length;
        internal bool Valid() => Slots(Ribbons) && Slots(Medals) && Xp == 5 * Ribbons.Length && Cash <= 275 * Ribbons.Length &&
            (Ribbons.Length == 0 || Cash > 0) && Progress != null &&
            Progress.All(p => p.Key is > 0 and <= 137 && p.Value > 0);

        internal static GameplayAwards212 Parse(JsonElement value)
        {
            if (value.ValueKind != JsonValueKind.Object ||
                !value.TryGetProperty("progress", out var progress) || progress.ValueKind != JsonValueKind.Object)
                return null;
            var award = value.Deserialize<GameplayAwards212>(new JsonSerializerOptions { PropertyNamingPolicy = JsonNamingPolicy.CamelCase });
            return award.Valid() && value.EnumerateObject().Count() == 5 &&
                progress.EnumerateObject().Count() == award.Progress.Count ? award : null;
        }

        internal bool Same(GameplayAwards212 other) => other != null && Xp == other.Xp && Cash == other.Cash &&
            Ribbons.SequenceEqual(other.Ribbons) && Medals.SequenceEqual(other.Medals) &&
            Progress.Count == other.Progress.Count && Progress.All(p => other.Progress.GetValueOrDefault(p.Key) == p.Value);
    }

    [JsonUnmappedMemberHandling(JsonUnmappedMemberHandling.Disallow)]
    public sealed class StoredAwards212
    {
        public SortedDictionary<int, int> Ribbons { get; init; } = new();
        public SortedSet<int> Medals { get; init; } = new();
        public uint Cash { get; set; }
        public SortedDictionary<byte, long> Progress { get; init; } = new();

        internal void Validate()
        {
            if (Ribbons == null || Medals == null || Progress == null ||
                Ribbons.Any(p => p.Key is < 0 or >= 128 || p.Value <= 0) ||
                Medals.Any(i => i is < 0 or >= 128) || Progress.Any(p => p.Key is 0 or > 137 || p.Value < 0))
                throw new InvalidDataException("Invalid 1793 character awards.");
        }

        // The career lane adds this optional property in migration 0005.
        // Retain only award-relevant contributions while that input is absent.
        internal static object Admission(StoredCharacter character)
        {
            var saved = character.Awards212 ?? new StoredAwards212();
            var totals = new SortedDictionary<byte, long>(saved.Progress);
            if (typeof(StoredCharacter).GetProperty("CareerStatistics")?.GetValue(character) is IReadOnlyDictionary<byte, long> career)
                foreach (var (stat, value) in career)
                    totals[stat] = Math.Max(value, totals.GetValueOrDefault(stat));
            return new { totals, medals = saved.Medals };
        }

        internal bool Apply(GameplayAwards212 award)
        {
            if (award.Cash > uint.MaxValue - Cash || award.Ribbons.Any(id => Ribbons.GetValueOrDefault(id) == int.MaxValue) ||
                award.Progress.Any(p => Progress.GetValueOrDefault(p.Key) > long.MaxValue - p.Value)) return false;
            Cash += award.Cash;
            foreach (int id in award.Ribbons) Ribbons[id] = Ribbons.GetValueOrDefault(id) + 1;
            Medals.UnionWith(award.Medals);
            foreach (var (stat, value) in award.Progress)
            {
                long previous = Progress.GetValueOrDefault(stat);
                Progress[stat] = stat == 19 ? Math.Max(previous, value) : previous + value;
            }
            return true;
        }

        public byte[] Blob()
        {
            Validate();
            const int maskStart = 3 + 256 * 4;
            byte[] bytes = new byte[maskStart + 8 * 4];
            bytes[0] = 0x90;
            bytes[1] = bytes[2] = 1;
            foreach (var (slot, count) in Ribbons)
                BinaryPrimitives.WriteInt32BigEndian(bytes.AsSpan(3 + 4 * slot), count);
            foreach (int slot in Medals)
                bytes[maskStart + 4 * (slot / 32) + 3 - slot % 32 / 8] |= (byte)(1 << (slot % 8));
            return bytes;
        }
    }
}
