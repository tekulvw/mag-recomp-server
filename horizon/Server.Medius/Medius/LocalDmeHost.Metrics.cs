using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;

namespace Server.Medius
{
    // Match lifecycle for the metrics endpoint (docs/metrics.md).
    public sealed partial class LocalDmeHost
    {
        const int RememberedMatches = 16;
        readonly Queue<string> _finishedMatches = new();
        long? _matchStarted;

        string _metricsWorld;

        /// <summary>This world's label: its worker ID, or the server status's name for the single world.
        /// Set it before start when several worlds without worker IDs share this process.</summary>
        public string MetricsWorld
        {
            get => _metricsWorld ?? _options.WorkerId ?? "gameplay";
            set => _metricsWorld = value;
        }

        /// <summary>Adds the humans waiting in this world's own queue, by game type.</summary>
        public void CountQueued(int[] byGameType)
        {
            lock (_gate)
                foreach (var ticket in _humanQueue.Snapshot())
                    if (ticket.Value.Alive) byGameType[ticket.Human.GameType] += ticket.Human.Size;
        }

        /// <summary>Called with _gate held before humans are accepted. A match starts with the first of
        /// them: a world whose humans all left forms a new match for the next one.</summary>
        void NoteMatchAdmission()
        {
            if (!_reservations.Values.Any(r => r.Accepted && IsLiveCohort(r))) _matchStarted = Stopwatch.GetTimestamp();
        }

        /// <summary>Called with _gate held. The worker can report one result in several replies.</summary>
        void NoteMatchFinished(GameplayMatchTerminal terminal)
        {
            if (_finishedMatches.Contains(terminal.MatchId)) return;
            if (_finishedMatches.Count == RememberedMatches) _finishedMatches.Dequeue();
            _finishedMatches.Enqueue(terminal.MatchId);
            MagMetrics.Shared.MatchFinished(MetricsWorld, _formedProfile?.GameType ?? _gameType, terminal.Reason,
                _matchStarted is long started ? Stopwatch.GetElapsedTime(started) : null);
            _matchStarted = null;
        }
    }
}
