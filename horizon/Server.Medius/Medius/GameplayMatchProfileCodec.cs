using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Json;

namespace Server.Medius
{
    /// <summary>The worker's acknowledged formation. A two-faction selection names the pair; a three-faction
    /// (Escalation) selection names <see cref="Factions"/> and <see cref="OwnerFaction"/> instead, and its pair
    /// fields are <see cref="MagMatchProfile.NoFaction"/>.</summary>
    public sealed record GameplaySelectedMatch(string FormationId,string ProfileId,int GameType,
        byte AttackingFaction,byte DefendingFaction, ulong? AdmissionEpoch = null)
    {
        /// <summary>Each team's faction in team order (three-faction selections only).</summary>
        public IReadOnlyList<byte> Factions { get; init; }
        /// <summary>The map's home faction (three-faction selections only).</summary>
        public byte? OwnerFaction { get; init; }

        /// <summary>Whether this selection names exactly <paramref name="profile"/>'s mode and factions.</summary>
        public bool Selects(MagMatchProfile profile) => profile != null && ProfileId == profile.ProfileId &&
            GameType == profile.GameType && AttackingFaction == profile.AttackingFaction && DefendingFaction == profile.DefendingFaction &&
            (Factions == null ? profile.Factions == null : profile.Factions != null && Factions.SequenceEqual(profile.Factions)) &&
            OwnerFaction == profile.OwnerFaction;
    }

    /// <summary>
    /// The match-profile contract shared with the Rust worker (<c>gameplay/src/match_profiles.rs</c>; see
    /// docs/three-team-design.md). A row or selection names either the two-faction pair
    /// (<c>attacking_faction</c> + <c>defending_faction</c>) or, for Escalation (game type 4) only, the three
    /// factions in team order (<c>factions</c>, any order of 0..2) and the map's <c>owner_faction</c>, never both.
    /// Three-faction rows are accepted only from a worker advertising <see cref="ThreeFactionCapability"/>.
    /// </summary>
    public static class GameplayMatchProfileCodec
    {
        /// <summary>Advertised by a worker whose hello carries any three-faction row.</summary>
        public const string ThreeFactionCapability = "three_faction_profiles_v1";

        static bool Id(string text,int minimum=1)=>text!=null&&text.Length>=minimum&&text.Length<=64&&
            text.All(c=>char.IsAsciiLetterOrDigit(c)||c=='-'||c=='_');
        static bool Fields(JsonElement row,params string[] fields)=>row.ValueKind==JsonValueKind.Object&&
            row.EnumerateObject().Count()==fields.Length&&row.EnumerateObject().Select(p=>p.Name).Distinct().Count()==fields.Length&&
            row.EnumerateObject().All(p=>fields.Contains(p.Name));
        static bool Pair(JsonElement row,out int mode,out byte attacker,out byte defender)
        {
            mode=-1;attacker=defender=255;
            return row.GetProperty("game_type").TryGetInt32(out mode)&&(mode is >= 0 and <= 2 || mode == MagMatchProfile.InterdictionGameType)&&
                row.GetProperty("attacking_faction").TryGetByte(out attacker)&&attacker<3&&
                row.GetProperty("defending_faction").TryGetByte(out defender)&&defender<3&&attacker!=defender;
        }
        // Escalation only: three distinct factions (team order, any order of 0..2) and an owner in 0..2.
        static bool Three(JsonElement row,out byte[] factions,out byte owner)
        {
            factions=null;owner=255;
            var list=row.GetProperty("factions");
            if(!row.GetProperty("game_type").TryGetInt32(out int mode)||mode!=MagMatchProfile.EscalationGameType||
                list.ValueKind!=JsonValueKind.Array||list.GetArrayLength()!=3)return false;
            var values=new byte[3];int i=0;
            foreach(var value in list.EnumerateArray())if(!value.TryGetByte(out values[i++]))return false;
            if(!MagMatchProfile.ValidFactions(values)||!row.GetProperty("owner_faction").TryGetByte(out owner)||owner>2)return false;
            factions=values;return true;
        }
        // The sides a row names: the pair, or (with the capability) the three factions. A row that names
        // both, neither, or only part of either is refused by the exact field list.
        static string[] SideFields(JsonElement row,bool threeFaction,out bool three)
        {
            three=row.ValueKind==JsonValueKind.Object&&(row.TryGetProperty("factions",out _)||row.TryGetProperty("owner_faction",out _));
            if(three&&!threeFaction)return null;
            return three?new[]{"factions","owner_faction"}:new[]{"attacking_faction","defending_faction"};
        }

        /// <param name="worldCapacity">The worker advertised <c>world_capacity_v1</c>. Only then may a row
        /// exceed 64 Characters (32 per side) or carry human caps, and every such large row must carry them.</param>
        public static bool Profiles(JsonElement rows,bool success,bool worldCapacity,out IReadOnlyList<MagMatchProfile> result)=>
            Profiles(rows,success,worldCapacity,false,out result);
        /// <param name="threeFaction">The worker advertised <see cref="ThreeFactionCapability"/>. Only then may a
        /// row name three factions.</param>
        public static bool Profiles(JsonElement rows,bool success,bool worldCapacity,bool threeFaction,out IReadOnlyList<MagMatchProfile> result)
        {
            result=null;
            if(rows.ValueKind!=JsonValueKind.Array||rows.GetArrayLength()>64||(!success&&rows.GetArrayLength()!=0))return false;
            var list=new List<MagMatchProfile>();var ids=new HashSet<string>(StringComparer.Ordinal);
            foreach(var row in rows.EnumerateArray())
            {
                var sides=SideFields(row,threeFaction,out bool three);
                if(sides==null)return false;
                bool hasSquad = row.TryGetProperty("squad_capacity", out var squadCapacity);
                bool hasCounts = row.TryGetProperty("squad_counts", out var squadCounts);
                bool hasBots = row.TryGetProperty("bot_fill_total", out var botFill);
                bool hasHumans = row.TryGetProperty("human_capacity", out var humanCapacity);
                bool hasTeamHumans = row.TryGetProperty("human_team_capacity", out var humanTeamCapacity);
                var required = new[] { "profile_id", "game_type" }.Concat(sides).Concat(new[] { "maximum_players", "team_capacity" });
                var fields = (hasSquad ? required.Concat(new[]{"squad_capacity","squad_counts"}) : required)
                    .Concat(hasBots ? new[]{"bot_fill_total"} : Array.Empty<string>())
                    .Concat(hasHumans ? new[]{"human_capacity","human_team_capacity"} : Array.Empty<string>()).ToArray();
                if(hasCounts!=hasSquad||hasHumans!=hasTeamHumans||(hasHumans&&!worldCapacity)||!Fields(row,fields))return false;
                int mode;byte attacker,defender,owner=255;byte[] factions=null;
                if(three){if(!Three(row,out factions,out owner))return false;mode=MagMatchProfile.EscalationGameType;attacker=defender=MagMatchProfile.NoFaction;}
                else if(!Pair(row,out mode,out attacker,out defender))return false;
                int teams=three?3:2;
                var id=row.GetProperty("profile_id").GetString();
                if(!Id(id)||!ids.Add(id)||!row.GetProperty("maximum_players").TryGetInt32(out var maximum)||
                    !row.GetProperty("team_capacity").TryGetInt32(out var team)||team<1||maximum<teams||maximum>team*teams)return false;
                // Without world_capacity_v1 a row keeps the original 64/32 bounds. A larger world
                // must say how many of its seats humans may take.
                if(mode==MagMatchProfile.InterdictionGameType && (maximum>128 || team>64))return false;
                bool large = MagWorldCapacity.IsLarge(maximum, team);
                if(large&&(!worldCapacity||!hasHumans||maximum>MagWorldCapacity.MaximumWorldCharacters||
                    team>MagWorldCapacity.MaximumTeamCharacters))return false;
                int? humans = null, teamHumans = null;
                if (hasHumans)
                {
                    if (!humanCapacity.TryGetInt32(out int total) || !humanTeamCapacity.TryGetInt32(out int side) ||
                        !MagWorldCapacity.ValidHumanCaps(maximum, team, total, side, teams)) return false;
                    humans = total; teamHumans = side;
                }
                int? squad = null;
                int[] counts = null;
                if (hasSquad)
                {
                    if (!squadCapacity.TryGetInt32(out int value) || value < 1 || value > team) return false;
                    squad = value;
                    if (squadCounts.ValueKind != JsonValueKind.Array || squadCounts.GetArrayLength() != teams) return false;
                    counts = squadCounts.EnumerateArray().Select(count => count.TryGetInt32(out int n) ? n : 0).ToArray();
                    if (counts.Any(count => count < 1 || count > 32)) return false;
                }
                int? bots = null;
                if (hasBots)
                {
                    if (!botFill.TryGetInt32(out int total) || total < 2 || total > maximum) return false;
                    bots = total;
                }
                var squadList=counts == null ? null : Array.AsReadOnly(counts);
                list.Add(three
                    ? MagMatchProfile.ThreeFactions(id,factions,owner,maximum,team,squad,squadList,bots,humans,teamHumans)
                    : new MagMatchProfile(id,mode,attacker,defender,maximum,team,squad,squadList,bots,humans,teamHumans));
            }
            result=list.AsReadOnly();return true;
        }
        public static bool Selection(JsonElement row,bool success,out GameplaySelectedMatch result)=>
            Selection(row,success,false,out result);
        /// <param name="threeFaction">Whether a three-faction selection may be accepted. A select reply carries
        /// no capabilities of its own, so the response codec accepts the form and the host matches it
        /// against the three-faction row it chose (<see cref="GameplaySelectedMatch.Selects"/>).</param>
        public static bool Selection(JsonElement row,bool success,bool threeFaction,out GameplaySelectedMatch result)
        {
            result=null;if(row.ValueKind==JsonValueKind.Null)return true;
            var sides=SideFields(row,threeFaction,out bool three);
            if(sides==null)return false;
            var required = new[] { "formation_id", "profile_id", "game_type" }.Concat(sides).ToArray();
            bool hasEpoch = row.TryGetProperty("admission_epoch", out var admissionEpoch);
            if(!success||!Fields(row,hasEpoch ? required.Append("admission_epoch").ToArray() : required))return false;
            int mode;byte attacker,defender,owner=255;byte[] factions=null;
            if(three){if(!Three(row,out factions,out owner))return false;mode=MagMatchProfile.EscalationGameType;attacker=defender=MagMatchProfile.NoFaction;}
            else if(!Pair(row,out mode,out attacker,out defender))return false;
            var formation=row.GetProperty("formation_id").GetString();var profile=row.GetProperty("profile_id").GetString();
            if(!Id(formation,16)||!Id(profile))return false;
            ulong? epoch = null;
            if (hasEpoch)
            {
                if (!admissionEpoch.TryGetUInt64(out ulong value) || value == 0) return false;
                epoch = value;
            }
            result=new GameplaySelectedMatch(formation,profile,mode,attacker,defender,epoch)
                {Factions=factions==null?null:Array.AsReadOnly(factions),OwnerFaction=three?owner:null};
            return true;
        }

        /// <summary>A profile row as the worker writes it in <c>hello</c>, in the worker's field order. A
        /// two-faction row is the bytes it always was.</summary>
        public static string Encode(MagMatchProfile profile)
        {
            ArgumentNullException.ThrowIfNull(profile);
            return Write(writer =>
            {
                writer.WriteString("profile_id", profile.ProfileId);
                writer.WriteNumber("game_type", profile.GameType);
                WriteSides(writer, profile.AttackingFaction, profile.DefendingFaction, profile.Factions, profile.OwnerFaction);
                writer.WriteNumber("maximum_players", profile.MaximumPlayers);
                writer.WriteNumber("team_capacity", profile.TeamCapacity);
                if (profile.SquadCapacity is int squad) writer.WriteNumber("squad_capacity", squad);
                if (profile.SquadCounts != null)
                {
                    writer.WriteStartArray("squad_counts");
                    foreach (int count in profile.SquadCounts) writer.WriteNumberValue(count);
                    writer.WriteEndArray();
                }
                if (profile.BotFillTotal is int bots) writer.WriteNumber("bot_fill_total", bots);
                if (profile.AdvertisedHumanCapacity is int humans) writer.WriteNumber("human_capacity", humans);
                if (profile.AdvertisedHumanTeamCapacity is int side) writer.WriteNumber("human_team_capacity", side);
            });
        }

        /// <summary>A selection as the worker's typed <c>selected_match</c>, in its declared field order.</summary>
        public static string Encode(GameplaySelectedMatch selection)
        {
            ArgumentNullException.ThrowIfNull(selection);
            return Write(writer =>
            {
                writer.WriteString("formation_id", selection.FormationId);
                writer.WriteString("profile_id", selection.ProfileId);
                writer.WriteNumber("game_type", selection.GameType);
                WriteSides(writer, selection.AttackingFaction, selection.DefendingFaction, selection.Factions, selection.OwnerFaction);
                if (selection.AdmissionEpoch is ulong epoch) writer.WriteNumber("admission_epoch", epoch);
            });
        }

        static void WriteSides(Utf8JsonWriter writer, byte attacking, byte defending, IReadOnlyList<byte> factions, byte? owner)
        {
            if (factions == null)
            {
                writer.WriteNumber("attacking_faction", attacking);
                writer.WriteNumber("defending_faction", defending);
                return;
            }
            writer.WriteStartArray("factions");
            foreach (byte faction in factions) writer.WriteNumberValue(faction);
            writer.WriteEndArray();
            writer.WriteNumber("owner_faction", owner ?? throw new InvalidDataException("A three-faction row needs its owner faction."));
        }

        static string Write(Action<Utf8JsonWriter> body)
        {
            using var stream = new MemoryStream();
            using (var writer = new Utf8JsonWriter(stream))
            {
                writer.WriteStartObject();
                body(writer);
                writer.WriteEndObject();
            }
            return Encoding.UTF8.GetString(stream.ToArray());
        }
    }
}
