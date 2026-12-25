using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text;

namespace Server.Medius
{
    /// <summary>
    /// Match, admission, queue and latency totals for the optional metrics endpoint (docs/metrics.md).
    /// Labels name worlds, modes, outcomes and fixed reasons only: never an account, character, player
    /// name, address or match ID. Recording is a short dictionary update, always on and rare (a few
    /// per player per minute); <see cref="Render"/> builds the text only when a scraper asks.
    /// </summary>
    public sealed class MagMetrics
    {
        static readonly double[] LatencyBounds = { 0.01, 0.025, 0.05, 0.075, 0.1, 0.15, 0.2, 0.3, 0.5, 1, 2.5 };
        static readonly double[] WaitBounds = { 1, 5, 15, 30, 60, 120, 300, 600, 1200, 1800 };
        static readonly double[] MatchBounds = { 60, 300, 600, 900, 1200, 1500, 1800, 2400, 3600 };

        /// <summary>The totals of this process. Declared after the bounds: static initializers run in order.</summary>
        public static MagMetrics Shared { get; } = new();

        sealed class Histogram
        {
            public readonly long[] Buckets;
            public long Count;
            public double Sum;
            public Histogram(int bounds) => Buckets = new long[bounds];
        }

        sealed record Family(string Name, string Help, double[] Bounds = null)
        {
            public readonly SortedDictionary<string, double> Totals = new(StringComparer.Ordinal);
            public readonly SortedDictionary<string, Histogram> Histograms = new(StringComparer.Ordinal);
        }

        readonly object _gate = new();
        readonly Family _roundTrips = new("mag_player_round_trip_seconds", "Player round-trip time, from a server echo to its answer.", LatencyBounds);
        readonly Family _queueWaits = new("mag_queue_wait_seconds", "Time an admitted human waited in the global queue.", WaitBounds);
        readonly Family _matchLengths = new("mag_match_duration_seconds", "Finished matches, from the first human admitted to the result.", MatchBounds);
        readonly Family _matches = new("mag_matches_finished_total", "Matches that reached a result, by winning side.");
        readonly Family _admissions = new("mag_admissions_total", "Humans offered to a world: accepted, deferred (they keep waiting) or refused.");
        readonly Family _unanswered = new("mag_admissions_unanswered_total", "Admissions the gameplay worker never answered.");
        readonly Family _releases = new("mag_player_releases_total", "Admitted humans who left a world, during the match or after its result.");
        readonly Family _interruptions = new("mag_world_stream_interruptions_total", "Times a healthy connection to a gameplay worker broke.");

        Family[] Families => new[] { _roundTrips, _queueWaits, _matchLengths, _matches, _admissions, _unanswered, _releases, _interruptions };

        public void RoundTrip(string world, TimeSpan elapsed) => Observe(_roundTrips, elapsed.TotalSeconds, ("world", world));

        public void QueueWait(int gameType, TimeSpan waited, int humans = 1)
        {
            for (int i = 0; i < humans; i++) Observe(_queueWaits, waited.TotalSeconds, ("mode", Mode(gameType)));
        }

        /// <param name="length">Null when no human admission started the match's clock.</param>
        public void MatchFinished(string world, int gameType, string reason, TimeSpan? length)
        {
            string winner = reason switch
            {
                "attacker_victory" => "attacker", "defender_victory" => "defender",
                // A three-faction match has no attacker: its teams are numbered in the map's order.
                "team_0_victory" => "team_0", "team_1_victory" => "team_1", "team_2_victory" => "team_2",
                _ => "unknown",
            };
            Add(_matches, 1, ("world", world), ("mode", Mode(gameType)), ("winner", winner));
            if (length is TimeSpan known) Observe(_matchLengths, known.TotalSeconds, ("world", world), ("mode", Mode(gameType)));
        }

        /// <param name="result">The join result sent to the client: 0 admitted, 6 not now, else refused.</param>
        public void Admission(string world, byte result, int humans = 1) =>
            Add(_admissions, humans, ("world", world), ("result", result switch { 0 => "accepted", 6 => "deferred", _ => "refused" }));

        public void AdmissionUnanswered(string world) => Add(_unanswered, 1, ("world", world));

        public void Released(string world, bool afterResult, string reason) =>
            Add(_releases, 1, ("world", world), ("phase", afterResult ? "results" : "match"), ("reason", reason));

        public void WorldStreamInterrupted(string world) => Add(_interruptions, 1, ("world", world));

        /// <summary>A mode's label: the portal's names for the game types, else the number.</summary>
        public static string Mode(int gameType) => gameType switch
        {
            0 => "sabotage", 1 => "acquisition", 2 => "domination", 3 => "suppression", 4 => "escalation", 5 => "interdiction",
            _ => gameType.ToString(CultureInfo.InvariantCulture),
        };

        long _failures;

        // Callers admit, release and route players: a defect here must cost a sample, never a player.
        void Record(Action record)
        {
            try { lock (_gate) record(); }
            catch (Exception) { System.Threading.Interlocked.Increment(ref _failures); }
        }

        void Add(Family family, double amount, params (string, string)[] labels) => Record(() =>
        {
            string key = Labels(labels);
            family.Totals[key] = family.Totals.GetValueOrDefault(key) + amount;
        });

        void Observe(Family family, double seconds, params (string, string)[] labels) => Record(() =>
        {
            seconds = Math.Max(0, seconds);
            string key = Labels(labels);
            if (!family.Histograms.TryGetValue(key, out var histogram))
                family.Histograms[key] = histogram = new Histogram(family.Bounds.Length);
            for (int i = 0; i < family.Bounds.Length; i++) if (seconds <= family.Bounds[i]) histogram.Buckets[i]++;
            histogram.Count++;
            histogram.Sum += seconds;
        });

        static string Labels(params (string Name, string Value)[] labels) => string.Join(",", labels.Select(label =>
            $"{label.Name}=\"{(label.Value ?? "").Replace("\\", "\\\\").Replace("\"", "\\\"").Replace("\n", "\\n")}\""));

        static string Number(double value) => value.ToString("R", CultureInfo.InvariantCulture);

        /// <summary>The totals in Prometheus text format 0.0.4.</summary>
        public string Render()
        {
            var text = new StringBuilder();
            lock (_gate)
            {
                foreach (var family in Families)
                {
                    Head(text, family.Name, family.Help, family.Bounds == null ? "counter" : "histogram");
                    foreach (var (labels, total) in family.Totals)
                        text.Append(family.Name).Append('{').Append(labels).Append("} ").Append(Number(total)).Append('\n');
                    foreach (var (labels, histogram) in family.Histograms)
                    {
                        for (int i = 0; i < family.Bounds.Length; i++)
                            text.Append(family.Name).Append("_bucket{").Append(labels).Append(",le=\"").Append(Number(family.Bounds[i]))
                                .Append("\"} ").Append(histogram.Buckets[i]).Append('\n');
                        text.Append(family.Name).Append("_bucket{").Append(labels).Append(",le=\"+Inf\"} ").Append(histogram.Count).Append('\n')
                            .Append(family.Name).Append("_sum{").Append(labels).Append("} ").Append(Number(histogram.Sum)).Append('\n')
                            .Append(family.Name).Append("_count{").Append(labels).Append("} ").Append(histogram.Count).Append('\n');
                    }
                }
            }
            Head(text, "mag_metrics_failures_total", "Samples lost to a defect in these metrics; should stay 0.", "counter");
            text.Append("mag_metrics_failures_total ").Append(System.Threading.Interlocked.Read(ref _failures)).Append('\n');
            return text.ToString();
        }

        static void Head(StringBuilder text, string name, string help, string type) =>
            text.Append("# HELP ").Append(name).Append(' ').Append(help).Append("\n# TYPE ").Append(name).Append(' ').Append(type).Append('\n');

        /// <summary>The current populations, from the same state as <c>GET /admin/v1/status</c>.</summary>
        public static string RenderStatus(IReadOnlyList<MagWorldStatus> worlds, IReadOnlyList<int> queuedByGameType, int? playersOnline,
            MagDmePortBudget ports, string mediusVersion)
        {
            var text = new StringBuilder();
            void Gauge(string name, string help, IEnumerable<(string Labels, double Value)> samples)
            {
                Head(text, name, help, "gauge");
                foreach (var (labels, value) in samples)
                    text.Append(name).Append(labels.Length == 0 ? "" : "{" + labels + "}").Append(' ').Append(Number(value)).Append('\n');
            }
            IEnumerable<(string, double)> One(double? value) => value is double known ? new[] { ("", known) } : Array.Empty<(string, double)>();

            Gauge("mag_medius_build_info", "The Medius version, as a label.", new[] { (Labels(("version", mediusVersion ?? "unknown")), 1d) });
            Gauge("mag_players_online", "Accounts holding a live login; absent when unknown.", One(playersOnline));
            Gauge("mag_queue_humans", "Humans waiting in the global queue.",
                queuedByGameType.Select((count, gameType) => (Labels(("mode", Mode(gameType))), (double)count)));
            Gauge("mag_dme_ports_in_use", "Humans holding a game port.", One(ports.InUse));
            Gauge("mag_dme_ports_capacity", "Game ports available to humans; absent when unbounded.", One(ports.Capacity));
            Gauge("mag_world_open", "1 while the world admits players; the state label says why not.",
                worlds.Select(world => (Labels(("world", world.WorkerId), ("state", world.State)), world.State == MagServerStatus.Open ? 1d : 0d)));
            var running = worlds.Where(world => world.Match != null).ToArray();
            Gauge("mag_match_humans", "Humans in the running match, by side; a three-faction match has team_0 to team_2.",
                running.SelectMany(world => Sides(world.Match).Select(side =>
                    (Labels(("world", world.WorkerId), ("mode", Mode(world.Match.GameType)), ("side", side.Name)), (double)side.Humans))));
            Gauge("mag_match_bots", "Bots filling the running match.", running.Select(world =>
                (Labels(("world", world.WorkerId), ("mode", Mode(world.Match.GameType))), (double)world.Match.Bots)));
            return text.ToString();
        }

        static IEnumerable<(string Name, int Humans)> Sides(MagWorldMatchStatus match) =>
            match.FactionHumans?.Select((humans, team) => ("team_" + team, humans)) ??
            new[] { ("attacker", match.AttackingHumans), ("defender", match.DefendingHumans) };

        /// <summary>The bundled Medius version; null when its notes cannot be read.</summary>
        public static string MediusVersion()
        {
            try { return MagServerNews.Current.MediusVersion; }
            catch (Exception error) when (error is System.IO.InvalidDataException || error is System.IO.IOException || error is UnauthorizedAccessException) { return null; }
        }

        /// <summary>One scrape of this process: the totals and the state of the configured registry, the
        /// local worlds by game type, or the single world.</summary>
        public static string Capture(MagWorldRegistry registry, LocalDmeHost single, MagLocalGameplayWorlds local, MagDmePortBudget ports, string markerDirectory, DateTime now, string mediusVersion)
        {
            ports ??= MagDmePortBudget.Unbounded();
            // Without a registry each world queues its own players.
            var queued = registry?.QueuedByGameType() ?? new int[MagMatchProfile.InterdictionGameType + 1];
            if (registry == null)
                foreach (var host in local?.AdminGameplayHosts().Select(world => world.Host) ?? (single == null ? Array.Empty<LocalDmeHost>() : new[] { single }))
                    host.CountQueued(queued);
            var worlds = registry?.StatusWorlds() ?? local?.StatusWorlds(ports.Capacity) ?? (single == null ? Array.Empty<MagWorldStatus>()
                : new[] { MagServerStatus.Describe("gameplay", false, single.GetPlacement(), ports.Capacity) });
            return RenderStatus(worlds, queued, MagServerStatus.PlayersOnline(markerDirectory, now), ports, mediusVersion) +
                Shared.Render();
        }
    }
}
