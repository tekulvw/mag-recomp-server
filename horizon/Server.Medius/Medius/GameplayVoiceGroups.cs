using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using Server.Dme;

namespace Server.Medius
{
    /// <summary>Strict reader for the world stream's voice_groups frame (voice_groups_v1):
    /// {"revision":n,"members":[{"reservation_id","player_id","side","listen","transmit"}]}.
    /// A 2.12 world's frame adds "numbering":"v212" (<see cref="VoiceGroupNumbering.V212"/>); its
    /// sides and groups are checked in that numbering, a frame without one in v1.0's.
    /// Each frame is the full table. A malformed frame fails the whole world frame.</summary>
    public static class GameplayVoiceGroupsCodec
    {
        public const int MaximumMembers = 256;

        static bool ExactFields(JsonElement value, params string[] expected) => ExactFields(value, expected, Array.Empty<string>());

        static bool ExactFields(JsonElement value, string[] expected, string[] optional)
        {
            if (value.ValueKind != JsonValueKind.Object) return false;
            var names = new HashSet<string>(StringComparer.Ordinal);
            int present = 0;
            foreach (var property in value.EnumerateObject())
            {
                if (!names.Add(property.Name)) return false;
                if (expected.Contains(property.Name)) present++;
                else if (!optional.Contains(property.Name)) return false;
            }
            return present == expected.Length;
        }

        static bool Identifier(string value) => value != null && value.Length >= 16 && value.Length <= 64 &&
            value.All(c => c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' || c == '-' || c == '_');

        static bool TryGroups(JsonElement value, int limit, VoiceGroupNumbering numbering, out IReadOnlyList<int> groups)
        {
            groups = null;
            if (value.ValueKind != JsonValueKind.Array || value.GetArrayLength() > limit) return false;
            var parsed = new List<int>();
            foreach (var item in value.EnumerateArray())
            {
                if (item.ValueKind != JsonValueKind.Number || !item.TryGetInt32(out var group) ||
                    !numbering.IsRelayGroup(group) || parsed.Contains(group)) return false;
                parsed.Add(group);
            }
            groups = parsed.AsReadOnly();
            return true;
        }

        public static bool TryParse(JsonElement value, out VoiceGroupsFrame frame)
        {
            frame = null;
            if (!ExactFields(value, new[] { "revision", "members" }, new[] { "numbering" }) ||
                !value.GetProperty("revision").TryGetUInt64(out var revision) || revision == 0) return false;
            var numbering = VoiceGroupNumbering.V1;
            if (value.TryGetProperty("numbering", out var named))
            {
                // Only 2.12 is ever named; v1.0 frames carry no numbering.
                if (named.ValueKind != JsonValueKind.String || named.GetString() != VoiceGroupNumbering.V212.Name) return false;
                numbering = VoiceGroupNumbering.V212;
            }
            var members = value.GetProperty("members");
            if (members.ValueKind != JsonValueKind.Array || members.GetArrayLength() > MaximumMembers) return false;
            var parsed = new List<VoiceGroupsMember>();
            var players = new HashSet<ushort>();
            var reservations = new HashSet<string>(StringComparer.Ordinal);
            foreach (var member in members.EnumerateArray())
            {
                if (!ExactFields(member, "reservation_id", "player_id", "side", "listen", "transmit")) return false;
                var reservation = member.GetProperty("reservation_id");
                if (reservation.ValueKind != JsonValueKind.String || !Identifier(reservation.GetString()) ||
                    !member.GetProperty("player_id").TryGetUInt16(out var player) ||
                    !member.GetProperty("side").TryGetByte(out var side) || side >= numbering.Teams ||
                    !TryGroups(member.GetProperty("listen"), VoiceGroupNumbers.MaxListenGroups, numbering, out var listen) ||
                    !TryGroups(member.GetProperty("transmit"), VoiceGroupNumbers.MaxTransmitGroups, numbering, out var transmit) ||
                    !players.Add(player) || !reservations.Add(reservation.GetString())) return false;
                parsed.Add(new VoiceGroupsMember(reservation.GetString(), player, side, listen, transmit));
            }
            frame = new VoiceGroupsFrame(revision, parsed.AsReadOnly()) { Numbering = numbering };
            return true;
        }
    }
}
