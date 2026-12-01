using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Server.Medius
{
    /// <summary>A running match in one world: counts only, never accounts.</summary>
    /// <param name="HumanCapacity">Humans the match's profile and configured row admit, before the DME port cap.</param>
    /// <param name="Bots">The profile's bot fill less the humans in the match; zero without bot fill.</param>
    /// <param name="HumanLimit">Humans the match can actually hold: <paramref name="HumanCapacity"/> within the server-wide DME port cap.</param>
    /// <param name="BotFill">The population bots fill the match to, humans included; null without bot fill.</param>
    /// <param name="Factions">A three-faction (Escalation) match's faction per team, in team order; null for a pair.
    /// Its <paramref name="AttackingFaction"/> and <paramref name="DefendingFaction"/> (and their humans) are then
    /// teams 0 and 1, kept for readers that know only a pair.</param>
    /// <param name="OwnerFaction">A three-faction match's home faction; null for a pair.</param>
    /// <param name="FactionHumans">A three-faction match's humans per team, in team order; null for a pair.</param>
    public sealed record MagWorldMatchStatus(string ProfileId, int GameType, int AttackingFaction, int DefendingFaction,
        int Humans, int AttackingHumans, int DefendingHumans, int HumanCapacity, int Bots, int WorldCapacity,
        int HumanLimit = 0, int? BotFill = null, IReadOnlyList<int> Factions = null, int? OwnerFaction = null,
        IReadOnlyList<int> FactionHumans = null);

    /// <summary>One configured world for the server status (<c>GET /admin/v1/status</c>).</summary>
    /// <param name="State">See <see cref="MagServerStatus.WorldState"/>.</param>
    /// <param name="GameTypes">Game types the world's profiles serve.</param>
    /// <param name="HumanCapacity">Humans the running match admits, or the most any profile admits.</param>
    /// <param name="Pending">Humans placed on this world and not admitted yet.</param>
    /// <param name="HumanLimit">Humans the world can actually hold: <paramref name="HumanCapacity"/> within the
    /// server-wide DME port cap, which every world shares.</param>
    /// <param name="WorldSize">Characters in the running match's world, or the largest profile's: humans and bots.</param>
    /// <param name="BotFill">The population bots fill the world to, humans included; null when no profile fills with bots.</param>
    public sealed record MagWorldStatus(string WorkerId, string State, IReadOnlyList<int> GameTypes, int HumanCapacity,
        MagWorldMatchStatus Match, int Pending, int HumanLimit = 0, int WorldSize = 0, int? BotFill = null);

    /// <summary>
    /// The read-only server status the accounts portal publishes on its status page: whether each
    /// configured world admits players, what it is playing, population counts, DME ports and the
    /// deployed versions. It carries counts only: no account, character or player name.
    /// </summary>
    public static class MagServerStatus
    {
        /// <summary>Admitting players.</summary>
        public const string Open = "open";
        /// <summary>Running, but the operator closed it to new players (registry <c>draining</c>).</summary>
        public const string Draining = "draining";
        /// <summary>Closed after a worker fault (unreachable at start, a failed tick, a foreign or
        /// refused incarnation, or the adoption cap); it reopens only when a matching worker is adopted.</summary>
        public const string Faulted = "faulted";
        /// <summary>Not faulted, but not ready for gameplay: starting, or its world stream lapsed.</summary>
        public const string Unavailable = "unavailable";

        static readonly Lazy<DateTime> ProcessStart = new(() =>
        {
            try { return System.Diagnostics.Process.GetCurrentProcess().StartTime.ToUniversalTime(); }
            catch (Exception error) when (error is InvalidOperationException || error is NotSupportedException ||
                error is System.ComponentModel.Win32Exception) { return DateTime.UtcNow; }
        });

        public static string WorldState(bool faulted, bool ready, bool draining) =>
            faulted ? Faulted : !ready ? Unavailable : draining ? Draining : Open;

        /// <summary>One world from its host's placement state.</summary>
        /// <param name="portCapacity">The server-wide DME port cap on humans (shared by every world); null when unbounded.</param>
        public static MagWorldStatus Describe(string workerId, bool faulted, LocalDmeWorkerPlacement placement, int? portCapacity = null)
        {
            ArgumentNullException.ThrowIfNull(placement);
            var profiles = placement.Profiles ?? Array.Empty<MagMatchProfile>();
            // Up to 64 the configured row also bounds humans; larger worlds keep their own caps beneath it.
            int rowHumans = placement.StartupPolicy?.MaximumPlayers ?? int.MaxValue;
            int Humans(MagMatchProfile profile) => Math.Min(profile.HumanCapacity, rowHumans);
            int Limit(int humans) => portCapacity is int ports ? Math.Min(humans, Math.Max(0, ports)) : humans;
            MagWorldMatchStatus match = null;
            if (placement.CurrentProfile is MagMatchProfile current)
            {
                int Side(byte faction) => placement.LiveTeamCounts != null && faction < placement.LiveTeamCounts.Count
                    ? placement.LiveTeamCounts[faction] : 0;
                int humans = placement.LiveCount;
                var teams = current.TeamFactions;
                match = new MagWorldMatchStatus(current.ProfileId, current.GameType, teams[0], teams[1],
                    humans, Side(teams[0]), Side(teams[1]), Humans(current),
                    current.BotFillTotal is int fill ? Math.Max(0, fill - humans) : 0, current.MaximumPlayers,
                    Limit(Humans(current)), current.BotFillTotal);
                if (current.ThreeFaction)
                    match = match with { Factions = Array.AsReadOnly(teams.Select(f => (int)f).ToArray()), OwnerFaction = current.OwnerFaction,
                        FactionHumans = Array.AsReadOnly(teams.Select(Side).ToArray()) };
            }
            int capacity = match?.HumanCapacity ?? (profiles.Count == 0 ? 0 : profiles.Max(Humans));
            int worldSize = match?.WorldCapacity ?? (profiles.Count == 0 ? 0 : profiles.Max(p => p.MaximumPlayers));
            int? botFill = match != null ? match.BotFill : profiles.Where(p => p.BotFill).Select(p => (int?)p.BotFillTotal).Max();
            return new MagWorldStatus(workerId, WorldState(faulted, placement.Ready, placement.Draining),
                Array.AsReadOnly(profiles.Select(p => p.GameType).Distinct().OrderBy(t => t).ToArray()),
                capacity, match, placement.PendingQueueCount, Limit(capacity), worldSize, botFill);
        }

        /// <summary>Distinct accounts holding a live login lease in any marker; null when none can be read.</summary>
        public static int? PlayersOnline(string markerDirectory, DateTime now)
        {
            if (string.IsNullOrEmpty(markerDirectory)) return null;
            try { return MagActiveAccounts.Read(markerDirectory, now)?.Count; }
            catch (Exception error) when (error is IOException || error is UnauthorizedAccessException ||
                error is InvalidDataException || error is System.Text.Json.JsonException || error is KeyNotFoundException ||
                error is FormatException || error is InvalidOperationException || error is ArgumentException)
            { return null; }
        }

        /// <summary>The status of this process: the configured registry, else the single local world.</summary>
        public static object Capture(MagWorldRegistry registry, LocalDmeHost single, MagDmePortBudget ports, string markerDirectory, DateTime now) =>
            Capture(registry, single, null, ports, markerDirectory, now);

        /// <summary>As above; <paramref name="local"/> (two local worlds by game type) is reported as mode
        /// <c>local-worlds</c> with one row per started world.</summary>
        public static object Capture(MagWorldRegistry registry, LocalDmeHost single, MagLocalGameplayWorlds local, MagDmePortBudget ports, string markerDirectory, DateTime now)
        {
            string mode;
            IReadOnlyList<MagWorldStatus> worlds;
            int[] queued;
            if (registry != null)
            {
                mode = "registry";
                worlds = registry.StatusWorlds();
                queued = registry.QueuedByGameType();
            }
            else if (local != null)
            {
                mode = "local-worlds";
                var capacity = (ports ?? MagDmePortBudget.Unbounded()).Capacity;
                worlds = local.AdminGameplayHosts().Select(host => Describe(host.WorkerId, false, host.Host.GetPlacement(), capacity)).ToArray();
                queued = new int[3];
            }
            else if (single != null)
            {
                mode = "single";
                worlds = new[] { Describe("gameplay", false, single.GetPlacement(), (ports ?? MagDmePortBudget.Unbounded()).Capacity) };
                queued = new int[3];
            }
            else
            {
                mode = "none";
                worlds = Array.Empty<MagWorldStatus>();
                queued = new int[3];
            }
            string mediusVersion = null, gameplayVersion = null;
            try { var news = MagServerNews.Current; mediusVersion = news.MediusVersion; gameplayVersion = news.GameplayVersion; }
            catch (Exception error) when (error is InvalidDataException || error is IOException || error is UnauthorizedAccessException) { }
            return Report(mode, worlds, queued, PlayersOnline(markerDirectory, now), ports ?? MagDmePortBudget.Unbounded(),
                mediusVersion, gameplayVersion, ProcessStart.Value, now);
        }

        // A three-faction match: the pair fields (teams 0 and 1, for readers that know only a pair) followed by
        // every team's faction and humans in team order and the map's home faction. A pair match never has these.
        static object ThreeFactionMatch(MagWorldMatchStatus match) => new
        {
            profile_id = match.ProfileId,
            game_type = match.GameType,
            attacking_faction = match.AttackingFaction,
            defending_faction = match.DefendingFaction,
            humans = match.Humans,
            attacking_humans = match.AttackingHumans,
            defending_humans = match.DefendingHumans,
            human_capacity = match.HumanCapacity,
            human_limit = match.HumanLimit,
            bots = match.Bots,
            bot_fill = match.BotFill,
            world_capacity = match.WorldCapacity,
            factions = match.Factions,
            owner_faction = match.OwnerFaction,
            faction_humans = match.FactionHumans,
        };

        /// <summary>The <c>GET /admin/v1/status</c> body.</summary>
        public static object Report(string mode, IReadOnlyList<MagWorldStatus> worlds, IReadOnlyList<int> queuedByGameType, int? playersOnline,
            MagDmePortBudget ports, string mediusVersion, string gameplayVersion, DateTime startedAt, DateTime now)
        {
            ArgumentNullException.ThrowIfNull(worlds);
            ArgumentNullException.ThrowIfNull(queuedByGameType);
            ArgumentNullException.ThrowIfNull(ports);
            return new
            {
                medius_version = mediusVersion,
                gameplay_version = gameplayVersion,
                started_at = startedAt.ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ", System.Globalization.CultureInfo.InvariantCulture),
                uptime_seconds = (long)Math.Max(0, (now.ToUniversalTime() - startedAt.ToUniversalTime()).TotalSeconds),
                mode,
                players_online = playersOnline,
                queued = queuedByGameType.Sum(),
                queued_by_game_type = queuedByGameType,
                dme_ports = new { capacity = ports.Capacity, in_use = ports.InUse },
                // Humans the whole server holds at once, across every world: the DME port cap.
                human_limit = ports.Capacity,
                worlds = worlds.Select(world => new
                {
                    worker_id = world.WorkerId,
                    state = world.State,
                    game_types = world.GameTypes,
                    // The row and profile cap, kept for older readers; human_limit is what the world can hold.
                    human_capacity = world.HumanCapacity,
                    human_limit = world.HumanLimit,
                    world_size = world.WorldSize,
                    bot_fill = world.BotFill,
                    pending = world.Pending,
                    match = world.Match == null ? null : world.Match.Factions != null ? ThreeFactionMatch(world.Match) : (object)new
                    {
                        profile_id = world.Match.ProfileId,
                        game_type = world.Match.GameType,
                        attacking_faction = world.Match.AttackingFaction,
                        defending_faction = world.Match.DefendingFaction,
                        humans = world.Match.Humans,
                        attacking_humans = world.Match.AttackingHumans,
                        defending_humans = world.Match.DefendingHumans,
                        human_capacity = world.Match.HumanCapacity,
                        human_limit = world.Match.HumanLimit,
                        bots = world.Match.Bots,
                        bot_fill = world.Match.BotFill,
                        world_capacity = world.Match.WorldCapacity,
                    },
                }).ToArray(),
            };
        }
    }
}
