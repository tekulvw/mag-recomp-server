using System;
using System.Collections.Generic;
using System.Linq;

namespace Server.Medius
{
    /// <param name="MaximumPlayers">World size: every Character the worker runs, humans and bots.</param>
    /// <param name="TeamCapacity">World size per side.</param>
    /// <param name="BotFillTotal">World population the worker fills with bots when it advertises
    /// <c>bot_fill_v1</c>; such a profile may start without a human on each side.</param>
    /// <param name="AdvertisedHumanCapacity">Humans per world, advertised with <c>world_capacity_v1</c>.
    /// Absent on rows of at most 64, whose every seat may be human.</param>
    /// <param name="AdvertisedHumanTeamCapacity">Humans per side, advertised with <c>world_capacity_v1</c>.</param>
    public sealed record MagMatchProfile(string ProfileId, int GameType, byte AttackingFaction,
        byte DefendingFaction, int MaximumPlayers, int TeamCapacity, int? SquadCapacity = null, IReadOnlyList<int> SquadCounts = null,
        int? BotFillTotal = null, int? AdvertisedHumanCapacity = null, int? AdvertisedHumanTeamCapacity = null)
    {
        public bool BotFill => BotFillTotal.HasValue;
        /// <summary>A world above the 64 Characters every older worker and Horizon supports.</summary>
        public bool LargeWorld => MagWorldCapacity.IsLarge(MaximumPlayers, TeamCapacity);
        /// <summary>Humans this world admits. Placement, late join and parties use this, never world size.</summary>
        public int HumanCapacity => AdvertisedHumanCapacity ?? MaximumPlayers;
        /// <summary>Humans one side admits.</summary>
        public int HumanTeamCapacity => AdvertisedHumanTeamCapacity ?? TeamCapacity;

        /// <summary>Internal game type of Escalation, the one three-faction mode (2.12 game type 1, mask
        /// <c>0x02</c>; see docs/three-team-design.md). v1.0 has no such game type.</summary>
        public const int EscalationGameType = 4;
        /// <summary>2.12 native type 3; separate from legacy Suppression (3).</summary>
        public const int InterdictionGameType = 5;
        /// <summary>The attacking and defending faction of a three-faction row, which has neither.</summary>
        public const byte NoFaction = 255;

        /// <summary>A three-faction row's faction for each team, in team (level slot) order: any order of
        /// 0..2. Null on a two-faction row, which names <see cref="AttackingFaction"/> and
        /// <see cref="DefendingFaction"/> instead.</summary>
        public IReadOnlyList<byte> Factions { get; init; }
        /// <summary>A three-faction row's home faction (the map's owner); null on a two-faction row.</summary>
        public byte? OwnerFaction { get; init; }

        /// <summary>A three-faction (Escalation) row.</summary>
        public bool ThreeFaction => Factions != null;
        /// <summary>Teams in the world: 2, or 3 for a three-faction row.</summary>
        public int TeamCount => Factions?.Count ?? 2;
        /// <summary>Each team's faction in team order: the pair (attacking first) or <see cref="Factions"/>.</summary>
        public IReadOnlyList<byte> TeamFactions => Factions ?? new[] { AttackingFaction, DefendingFaction };
        /// <summary>Whether a human of <paramref name="faction"/> plays in this world.</summary>
        public bool Serves(byte faction) => TeamOf(faction) >= 0;
        /// <summary>The team a faction plays on (the attacking side is team 0 of a pair), or -1.</summary>
        public int TeamOf(byte faction)
        {
            if (Factions == null) return faction == AttackingFaction ? 0 : faction == DefendingFaction ? 1 : -1;
            for (int team = 0; team < Factions.Count; team++) if (Factions[team] == faction) return team;
            return -1;
        }

        /// <summary>A three-faction (Escalation) row. Its pair fields are <see cref="NoFaction"/>, so code
        /// that knows only the pair never matches one of its factions.</summary>
        public static MagMatchProfile ThreeFactions(string profileId, IReadOnlyList<byte> factions, byte ownerFaction,
            int maximumPlayers, int teamCapacity, int? squadCapacity = null, IReadOnlyList<int> squadCounts = null,
            int? botFillTotal = null, int? advertisedHumanCapacity = null, int? advertisedHumanTeamCapacity = null) =>
            new(profileId, EscalationGameType, NoFaction, NoFaction, maximumPlayers, teamCapacity, squadCapacity, squadCounts,
                botFillTotal, advertisedHumanCapacity, advertisedHumanTeamCapacity)
            { Factions = factions == null ? null : Array.AsReadOnly(factions.ToArray()), OwnerFaction = ownerFaction };

        /// <summary>A valid three-faction list: three distinct factions in 0..2, in any order.</summary>
        public static bool ValidFactions(IReadOnlyList<byte> factions) =>
            factions != null && factions.Count == 3 && factions.All(faction => faction < 3) && factions.Distinct().Count() == 3;
    }

    /// <summary>World size and human capacity bounds (the <c>world_capacity_v1</c> contract).</summary>
    public static class MagWorldCapacity
    {
        public const string Capability = "world_capacity_v1";
        /// <summary>The largest world older workers and Horizons know: 64 Characters, 32 per side.
        /// Rows up to this size keep their original meaning: every seat may be human.</summary>
        public const int LegacyWorldCharacters = 64;
        public const int LegacyTeamCharacters = 32;
        /// <summary>The retail client's Character pool.</summary>
        public const int MaximumWorldCharacters = 256;
        public const int MaximumTeamCharacters = 128;
        /// <summary>Human caps for a world above 64 Characters.</summary>
        public const int MaximumHumans = 32;
        public const int MaximumHumansPerTeam = 16;
        /// <summary>The largest per-side human count the matchmaking <c>ulong</c> masks count
        /// correctly (bit <c>n + 1</c> must stay below bit 64).</summary>
        public const int MaximumMaskedSide = 62;

        public static bool IsLarge(int maximumPlayers, int teamCapacity) =>
            maximumPlayers > LegacyWorldCharacters || teamCapacity > LegacyTeamCharacters;

        /// <summary>Human caps a row may advertise for its world size (<paramref name="teams"/> teams).</summary>
        public static bool ValidHumanCaps(int maximumPlayers, int teamCapacity, int humans, int humansPerTeam, int teams = 2) =>
            humansPerTeam >= 1 && humansPerTeam <= Math.Min(MaximumHumansPerTeam, teamCapacity) &&
            humans >= humansPerTeam && humans <= Math.Min(Math.Min(MaximumHumans, maximumPlayers), teams * humansPerTeam);
    }
    public sealed record MagQueuedHuman(string TicketId, int GameType, byte Faction, long Order, int Size = 1);
    public sealed record MagFactionSelection(MagMatchProfile Profile, IReadOnlyList<MagQueuedHuman> Players);

    /// <summary>Pure saved-faction matchmaking. Callers supply real human tickets,
    /// persist the selected formation, and commit queue removal themselves.</summary>
    public static class MagFactionMatchmaking
    {
        /// <param name="lastMaps">Turns on avoiding map repeats: the <see cref="MapKeys"/> key of the map each
        /// ticket's human was last put on, by ticket; a human without one is absent. Null (the default) leaves
        /// selection exactly as it is without the feature. It only narrows the choice between matches that can
        /// form now (<see cref="AvoidRepeats"/>), so it never delays or refuses one.</param>
        public static MagFactionSelection Select(IReadOnlyList<MagQueuedHuman> waiting,
            IReadOnlyList<MagMatchProfile> profiles, int minimumPlayers, int maximumPlayers,
            int[] minimumPerTeam, Func<int, int> nextRandom, bool preferQueuedOpponent = false, string pinnedProfileId = null,
            IReadOnlyDictionary<string, string> lastMaps = null)
        {
            var ordered = ValidateWaiting(waiting);
            ValidateOptions(minimumPlayers, maximumPlayers, minimumPerTeam);
            if (profiles == null) throw new ArgumentNullException(nameof(profiles));
            if (nextRandom == null) throw new ArgumentNullException(nameof(nextRandom));
            var ids = new HashSet<string>(StringComparer.Ordinal);
            foreach (var profile in profiles)
            {
                ValidateProfile(profile);
                if (!ids.Add(profile.ProfileId)) throw new ArgumentException("Duplicate match profile identity.", nameof(profiles));
            }
            // A new opposing formation needs a human on each side, even when the
            // operator's generic startup policy permits solo matches, unless the
            // worker fills that profile with bots. A bot-filled profile uses the
            // operator's minima as configured, so one human may start it.
            var feasible = profiles.Select(p => Cohort(ordered, p, FormationMinimum(p, minimumPlayers),
                    maximumPlayers, FormationMinima(p, minimumPerTeam)))
                .Where(selection => selection != null).ToArray();
            if (feasible.Length == 0) return null;

            var oldest = feasible.SelectMany(selection => selection.Players)
                .OrderBy(player => player.Order).ThenBy(player => player.TicketId, StringComparer.Ordinal).First();
            var candidates = feasible.Where(selection => selection.Profile.GameType == oldest.GameType &&
                selection.Profile.Serves(oldest.Faction)).ToArray();
            // A development pin (MagDevelopmentProfilePins) forms its profile whenever that profile serves the
            // oldest human's faction and can form now; otherwise the ordinary choice below applies.
            if (pinnedProfileId != null &&
                candidates.FirstOrDefault(selection => selection.Profile.ProfileId == pinnedProfileId) is { } pinned)
                return pinned;
            var maps = lastMaps == null ? null : MapKeys(profiles);
            // A three-faction world has every faction on its own team: no opponent to draw and no
            // orientation. Its game type has only three-faction rows, so the choice is the map, at random.
            if (candidates[0].Profile.ThreeFaction)
            {
                candidates = AvoidRepeats(candidates, oldest, lastMaps, maps);
                return candidates[Draw(nextRandom, candidates.Length)];
            }
            byte Opponent(MagFactionSelection selection) => selection.Profile.AttackingFaction == oldest.Faction
                ? selection.Profile.DefendingFaction : selection.Profile.AttackingFaction;
            byte[] Opponents() => candidates.Select(Opponent).Distinct().OrderBy(f => f).ToArray();
            // A faction with humans waiting is chosen before map repeats are looked at: humans meeting
            // humans matters more than a new map. Only a drawn opponent may be narrowed by the map.
            byte? queued = preferQueuedOpponent ? QueuedOpponent(ordered, oldest.GameType, Opponents()) : null;
            if (queued is byte waitingFaction) candidates = candidates.Where(selection => Opponent(selection) == waitingFaction).ToArray();
            candidates = AvoidRepeats(candidates, oldest, lastMaps, maps);
            var opponents = Opponents();
            byte opponent = queued ?? opponents[Draw(nextRandom, opponents.Length)];
            // Draw roles independently of map/profile count.
            var orientations = candidates.Where(selection => Opponent(selection) == opponent)
                .GroupBy(selection => selection.Profile.AttackingFaction == oldest.Faction)
                .OrderByDescending(group => group.Key).Select(group => group.ToArray()).ToArray();
            var rows = orientations[Draw(nextRandom, orientations.Length)];
            // Several maps with the same ordered factions: the first feasible supplied profile, or, when
            // avoiding repeats, a random one, so that every map the operator supplies is played.
            return lastMaps == null || rows.Length == 1 ? rows[0] : rows[Draw(nextRandom, rows.Length)];
        }

        /// <summary>Which map each profile plays, by profile id: equal keys are the same map. A worker's row does
        /// not name its map, so the key comes from what it does say. A pair row's defender is always the map's
        /// home faction (the worker derives it from the map's owner), so its map is the home map of that faction in that
        /// mode, whichever faction attacks. When a mode has several rows for one ordered pair they are different
        /// maps, told apart by their position among that pair's rows; workers list the maps in one order. A
        /// three-faction row is one map, named by its profile id.</summary>
        public static IReadOnlyDictionary<string, string> MapKeys(IReadOnlyList<MagMatchProfile> profiles)
        {
            ArgumentNullException.ThrowIfNull(profiles);
            var keys = new Dictionary<string, string>(StringComparer.Ordinal);
            var rowsOfPair = new Dictionary<(int, byte, byte), int>();
            foreach (var profile in profiles)
            {
                if (profile.ThreeFaction) { keys.Add(profile.ProfileId, $"{profile.GameType}:{profile.ProfileId}"); continue; }
                var pair = (profile.GameType, profile.AttackingFaction, profile.DefendingFaction);
                rowsOfPair.TryGetValue(pair, out int position);
                rowsOfPair[pair] = position + 1;
                keys.Add(profile.ProfileId, $"{profile.GameType}:home{profile.DefendingFaction}:{position}");
            }
            return keys;
        }

        /// <summary>The candidates whose map is not the one the oldest human was last put on, and of those the
        /// ones that repeat a map for the fewest others they would seat. All candidates when every one repeats
        /// (or <paramref name="lastMaps"/> is null). A candidate that would seat fewer humans than another is
        /// not taken for its map: nobody is left waiting to avoid a repeat.</summary>
        static MagFactionSelection[] AvoidRepeats(MagFactionSelection[] candidates, MagQueuedHuman oldest,
            IReadOnlyDictionary<string, string> lastMaps, IReadOnlyDictionary<string, string> maps)
        {
            if (lastMaps == null) return candidates;
            int Repeated(MagFactionSelection selection, IEnumerable<MagQueuedHuman> players) => players
                .Where(player => lastMaps.TryGetValue(player.TicketId, out var last) && last == maps[selection.Profile.ProfileId])
                .Sum(player => player.Size);
            int Seated(MagFactionSelection selection) => selection.Players.Sum(player => player.Size);
            int seated = candidates.Max(Seated);
            var fresh = candidates.Where(selection => Seated(selection) == seated && Repeated(selection, new[] { oldest }) == 0).ToArray();
            if (fresh.Length == 0) return candidates;
            int fewest = fresh.Min(selection => Repeated(selection, selection.Players));
            return fresh.Where(selection => Repeated(selection, selection.Players) == fewest).ToArray();
        }

        /// <summary>Of the opponent factions a formation may face, the one with the most humans queued for the
        /// mode, the older queue on a tie; null when none has a queued human (the opponent is then drawn).
        /// 2.12 local worlds use it, so a human whose faction several attackers share (S.V.E.R. on Sabotage)
        /// is matched against a faction that is waiting rather than one nobody queued for.</summary>
        static byte? QueuedOpponent(MagQueuedHuman[] ordered, int gameType, IReadOnlyList<byte> opponents)
        {
            byte? best = null;
            int bestSize = 0, bestFirst = int.MaxValue;
            foreach (byte faction in opponents)
            {
                int size = 0, first = int.MaxValue;
                for (int i = 0; i < ordered.Length; i++)
                {
                    if (ordered[i].GameType != gameType || ordered[i].Faction != faction) continue;
                    size += ordered[i].Size;
                    first = Math.Min(first, i);
                }
                if (size > bestSize || (size == bestSize && size > 0 && first < bestFirst))
                { best = faction; bestSize = size; bestFirst = first; }
            }
            return best;
        }

        /// <summary>Human total required to form a new match on this profile: one per team unless the
        /// worker fills it with bots, then one.</summary>
        public static int FormationMinimum(MagMatchProfile profile, int configured) =>
            profile?.BotFill == true ? Math.Max(1, configured) : Math.Max(profile?.TeamCount ?? 2, configured);

        /// <summary>Per-team human minima required to form a new match on this profile, in team order: the
        /// operator's minima (<see cref="TeamMinima"/>), at least one each unless the worker fills the profile
        /// with bots.</summary>
        public static int[] FormationMinima(MagMatchProfile profile, IReadOnlyList<int> configured) =>
            TeamMinima(profile, configured).Select(minimum => Math.Max(profile?.BotFill == true ? 0 : 1, minimum)).ToArray();

        /// <summary>The operator's minima in this profile's team order. A pair's are per role (attacking,
        /// defending) and stay as given. A three-faction world's are per faction (0 Valor, 1 Raven,
        /// 2 S.V.E.R.), because each map puts the factions in its own team slots; team t takes the minimum
        /// of the faction it plays. Without a profile they stay as given.</summary>
        public static int[] TeamMinima(MagMatchProfile profile, IReadOnlyList<int> configured)
        {
            ArgumentNullException.ThrowIfNull(configured);
            if (profile?.ThreeFaction != true || configured.Count != 3) return configured.ToArray();
            return profile.Factions.Select(faction => configured[faction]).ToArray();
        }

        /// <summary>Select oldest eligible humans for an already fixed pair.
        /// Unlike new formation, one human may late join either configured side.</summary>
        public static MagFactionSelection ForProfile(IReadOnlyList<MagQueuedHuman> waiting,
            MagMatchProfile profile, int minimumPlayers, int maximumPlayers, int[] minimumPerTeam)
        {
            var ordered = ValidateWaiting(waiting);
            ValidateOptions(minimumPlayers, maximumPlayers, minimumPerTeam);
            ValidateProfile(profile);
            return Cohort(ordered, profile, minimumPlayers, maximumPlayers, minimumPerTeam);
        }

        static MagFactionSelection Cohort(MagQueuedHuman[] ordered, MagMatchProfile profile,
            int minimumPlayers, int maximumPlayers, int[] minima)
        {
            int maximum = Math.Min(maximumPlayers, profile.HumanCapacity);
            // Minima name one entry per team; a world of another team count cannot form under them.
            if (minima.Length != profile.TeamCount || minimumPlayers > maximum || minima.Sum(minimum => (long)minimum) > maximum ||
                minima.Any(minimum => minimum > profile.HumanTeamCapacity)) return null;
            var eligible = ordered.Where(player => player.GameType == profile.GameType && profile.Serves(player.Faction)).ToArray();
            if (eligible.Any(player => player.Size != 1))
            {
                // Parties reach only registry worlds, which serve two teams.
                if (profile.ThreeFaction)
                    throw new InvalidOperationException("Three-faction matchmaking places solo humans only.");
                return GroupedCohort(eligible, profile, minimumPlayers, maximum, minima);
            }

            var roles = profile.TeamFactions;
            var selected = new List<MagQueuedHuman>();
            var ids = new HashSet<string>(StringComparer.Ordinal);
            var counts = new int[roles.Count];
            for (int team = 0; team < roles.Count; team++)
            {
                var required = eligible.Where(player => player.Faction == roles[team]).Take(minima[team]).ToArray();
                if (required.Length < minima[team]) return null;
                selected.AddRange(required);
                foreach (var player in required) ids.Add(player.TicketId);
                counts[team] = required.Length;
            }
            foreach (var player in eligible)
            {
                if (selected.Count >= maximum) break;
                int team = profile.TeamOf(player.Faction);
                if (counts[team] >= profile.HumanTeamCapacity || !ids.Add(player.TicketId)) continue;
                selected.Add(player);
                counts[team]++;
            }
            if (selected.Count < minimumPlayers) return null;
            return new MagFactionSelection(profile, Array.AsReadOnly(selected.OrderBy(player => player.Order)
                .ThenBy(player => player.TicketId, StringComparer.Ordinal).ToArray()));
        }

        static MagFactionSelection GroupedCohort(MagQueuedHuman[] eligible, MagMatchProfile profile,
            int minimum, int maximum, int[] minima)
        {
            // The masks count humans per side, never world size. Bit side + 1 must stay
            // inside the ulong, or the shifts below would silently wrap.
            int side = profile.HumanTeamCapacity;
            if (side > MagWorldCapacity.MaximumMaskedSide)
                throw new InvalidOperationException("Grouped matchmaking masks count at most 62 humans per side.");
            var units = eligible.Where(player => player.Size == 1 || player.Size <= profile.SquadCapacity.GetValueOrDefault()).ToArray();
            int attackingLimit = profile.SquadCounts?[0] ?? 0;
            int defendingLimit = profile.SquadCounts?[1] ?? 0;
            var attackers = new ulong[units.Length + 1, attackingLimit + 1];
            var defenders = new ulong[units.Length + 1, defendingLimit + 1];
            for (int cap = 0; cap <= attackingLimit; cap++) attackers[units.Length, cap] = 1;
            for (int cap = 0; cap <= defendingLimit; cap++) defenders[units.Length, cap] = 1;
            for (int i = units.Length - 1; i >= 0; i--)
            {
                var unit = units[i];
                bool attacker = unit.Faction == profile.AttackingFaction;
                void AddUnit(ulong[,] counts, int limit, bool belongs)
                {
                    for (int cap = 0; cap <= limit; cap++)
                    {
                        ulong possible = counts[i + 1, cap];
                        int cost = unit.Size == 1 ? 0 : 1;
                        if (belongs && cap >= cost) possible |= counts[i + 1, cap - cost] << unit.Size;
                        counts[i, cap] = possible;
                    }
                }
                AddUnit(attackers, attackingLimit, attacker);
                AddUnit(defenders, defendingLimit, !attacker);
            }

            bool Fits(ulong leftCounts, ulong rightCounts, int a, int d)
            {
                for (int left = Math.Max(0, minima[0] - a); left <= side - a; left++)
                {
                    if ((leftCounts & (1UL << left)) == 0) continue;
                    int low = Math.Max(0, Math.Max(minima[1] - d, minimum - a - d - left));
                    int high = Math.Min(side - d, maximum - a - d - left);
                    if (high < low) continue;
                    ulong mask = ((1UL << (high + 1)) - 1) ^ ((1UL << low) - 1);
                    if ((rightCounts & mask) != 0) return true;
                }
                return false;
            }

            // Reserve parties before solos and budget each party a distinct eligible squad.
            bool CanFinish(int index, int a, int d, int attackingSquads, int defendingSquads) =>
                Fits(attackers[index, attackingSquads], defenders[index, defendingSquads], a, d);

            if (!CanFinish(0, 0, 0, attackingLimit, defendingLimit)) return null;
            var selected = new List<MagQueuedHuman>();
            int a = 0, d = 0;
            int attackingSquads = attackingLimit, defendingSquads = defendingLimit;
            for (int i = 0; i < units.Length; i++)
            {
                var unit = units[i];
                bool attacker = unit.Faction == profile.AttackingFaction;
                int nextA = a + (attacker ? unit.Size : 0);
                int nextD = d + (attacker ? 0 : unit.Size);
                int nextAttackingSquads = attackingSquads - (attacker && unit.Size > 1 ? 1 : 0);
                int nextDefendingSquads = defendingSquads - (!attacker && unit.Size > 1 ? 1 : 0);
                if (nextAttackingSquads < 0 || nextDefendingSquads < 0 ||
                    !CanFinish(i + 1, nextA, nextD, nextAttackingSquads, nextDefendingSquads)) continue;
                selected.Add(unit);
                a = nextA; d = nextD;
                attackingSquads = nextAttackingSquads;
                defendingSquads = nextDefendingSquads;
            }
            return new MagFactionSelection(profile, selected.AsReadOnly());
        }

        static MagQueuedHuman[] ValidateWaiting(IReadOnlyList<MagQueuedHuman> waiting)
        {
            if (waiting == null) throw new ArgumentNullException(nameof(waiting));
            var ids = new HashSet<string>(StringComparer.Ordinal);
            foreach (var player in waiting)
                if (player == null || string.IsNullOrWhiteSpace(player.TicketId) || !MatchmadeMode(player.GameType) ||
                    player.Faction > 2 || player.Size < 1 || player.Size > 32 || !ids.Add(player.TicketId))
                    throw new ArgumentException("Human tickets require unique identities, mode 0..2, 4 or 5 and saved faction 0..2.", nameof(waiting));
            return waiting.OrderBy(player => player.Order).ThenBy(player => player.TicketId, StringComparer.Ordinal).ToArray();
        }

        /// <summary>Game types faction matchmaking forms: the two-faction modes 0..2/5 and three-faction Escalation.</summary>
        static bool MatchmadeMode(int gameType) => gameType is >= 0 and <= 2 || gameType == MagMatchProfile.EscalationGameType || gameType == MagMatchProfile.InterdictionGameType;

        // A pair row: two different factions, modes 0..2/5. A three-faction row: Escalation only, three
        // distinct factions in any order, an owner faction and no pair.
        static bool ValidSides(MagMatchProfile profile) => profile.ThreeFaction
            ? profile.GameType == MagMatchProfile.EscalationGameType && MagMatchProfile.ValidFactions(profile.Factions) &&
                profile.OwnerFaction is < 3 && profile.AttackingFaction == MagMatchProfile.NoFaction &&
                profile.DefendingFaction == MagMatchProfile.NoFaction
            : (profile.GameType is >= 0 and <= 2 || profile.GameType == MagMatchProfile.InterdictionGameType) && profile.OwnerFaction == null && profile.AttackingFaction <= 2 &&
                profile.DefendingFaction <= 2 && profile.AttackingFaction != profile.DefendingFaction;

        static void ValidateProfile(MagMatchProfile profile)
        {
            if (profile == null) throw new ArgumentNullException(nameof(profile));
            if (string.IsNullOrWhiteSpace(profile.ProfileId) || !ValidSides(profile) || profile.MaximumPlayers < 1 ||
                profile.MaximumPlayers > MagWorldCapacity.MaximumWorldCharacters || profile.TeamCapacity < 1 ||
                profile.TeamCapacity > MagWorldCapacity.MaximumTeamCharacters ||
                (profile.GameType == MagMatchProfile.InterdictionGameType && (profile.MaximumPlayers > 128 || profile.TeamCapacity > 64)) ||
                profile.AdvertisedHumanCapacity.HasValue != profile.AdvertisedHumanTeamCapacity.HasValue ||
                (profile.LargeWorld && !profile.AdvertisedHumanCapacity.HasValue) ||
                (profile.AdvertisedHumanCapacity.HasValue && !MagWorldCapacity.ValidHumanCaps(profile.MaximumPlayers,
                    profile.TeamCapacity, profile.AdvertisedHumanCapacity.Value, profile.AdvertisedHumanTeamCapacity.Value, profile.TeamCount)) ||
                (profile.SquadCapacity.HasValue && (profile.SquadCapacity < 1 || profile.SquadCapacity > profile.TeamCapacity)) ||
                (profile.SquadCounts != null && (profile.SquadCounts.Count != profile.TeamCount || profile.SquadCounts.Any(n => n < 1 || n > 32))) ||
                (profile.BotFillTotal.HasValue && (profile.BotFillTotal < 2 || profile.BotFillTotal > profile.MaximumPlayers)))
                throw new ArgumentException("Profiles require an identity, mode 0..2/5 with opposing factions (or Escalation with three), and bounded capacities.", nameof(profile));
        }

        static void ValidateOptions(int minimumPlayers, int maximumPlayers, int[] minimumPerTeam)
        {
            if (minimumPerTeam == null) throw new ArgumentNullException(nameof(minimumPerTeam));
            if (minimumPlayers < 1 || maximumPlayers < minimumPlayers || maximumPlayers > 64 ||
                minimumPerTeam.Length is not (2 or 3) || minimumPerTeam.Any(n => n < 0 || n > maximumPlayers) ||
                minimumPerTeam.Sum(n => (long)n) > maximumPlayers)
                throw new ArgumentException("Match minima and maximum must fit the bounded total and two or three nonnegative team minima.");
        }

        static int Draw(Func<int, int> nextRandom, int count)
        {
            int result = nextRandom(count);
            if (result < 0 || result >= count)
                throw new ArgumentOutOfRangeException(nameof(nextRandom), "Random draw must lie within the requested exclusive bound.");
            return result;
        }
    }
}
