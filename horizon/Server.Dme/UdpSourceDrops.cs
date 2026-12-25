using System.Net;

namespace Server.Dme
{
    /// <summary>Counts one client's game messages the DME refused because they came from another UDP
    /// source than the one its CONNECT_AUX_UDP was accepted from, words a rate-limited log line, and
    /// tells a client that moved for good (<see cref="HasMoved"/>) from someone else's packets.
    /// A player whose router or load balancer moves them to a new source port stays refused: nothing in
    /// a datagram proves who sent it (docs/configured-world-registry.md, "A client whose UDP source changes"). The line never holds an address, a port,
    /// an account or a payload.</summary>
    public sealed class UdpSourceDrops
    {
        public const string LogPrefix = "DME UDP dropped from a changed source:";
        public const string EndedLogPrefix = "DME UDP session ended:";
        /// <summary>The reason in the ended line and in the reservation's release line.</summary>
        public const string EndedReason = "udp_source_moved";
        public const int LogIntervalMs = 10_000;

        /// <summary>How long nothing at all may have come from the accepted source before its client counts
        /// as moved. This is what keeps forged packets from ending a session. A spawned player's updates
        /// are at most about 2 s apart and a loading client's under 20 s; besides them the client sends a
        /// UDP keep-alive every 15 s, of which this allows one to be lost.</summary>
        public const int MovedKnownSilentMs = 35_000;
        /// <summary>How long one new source must have kept sending game messages.</summary>
        public const int MovedNewSourceMs = 20_000;
        /// <summary>A longer pause between the new source's messages starts its time again. It also covers a
        /// stalled server loop, which sees the messages queued meanwhile late and all at once.</summary>
        public const int MovedMaxGapMs = 5_000;

        readonly object _gate = new object();
        long? _lastFromKnown, _lastLog;
        long _pending, _connects;
        bool _sameAddress, _otherAddress;
        EndPoint _newSource;
        long _newFirst, _newLast;

        /// <summary>Messages refused since the client connected.</summary>
        public long Total { get; private set; }

        /// <summary>Any message, keep-alives included, came from the accepted source.</summary>
        public void FromKnownSource(long nowMs) { lock (_gate) { _lastFromKnown = nowMs; _newSource = null; } }

        /// <summary>Takes one refused message and says whether its client moved to that source for good: the
        /// same address, one port that kept sending, and a silent accepted source. The first new source
        /// is followed until it pauses; others sending meanwhile neither help nor hinder it.</summary>
        public bool HasMoved(EndPoint source, bool sameAddress, long nowMs, out string evidence)
        {
            evidence = null;
            lock (_gate)
            {
                if (!sameAddress || !_lastFromKnown.HasValue) return false;
                if (_newSource == null || nowMs - _newLast > MovedMaxGapMs) (_newSource, _newFirst) = (source, nowMs);
                else if (!_newSource.Equals(source)) return false;
                _newLast = nowMs;
                long silent = nowMs - _lastFromKnown.Value, sending = nowMs - _newFirst;
                if (silent < MovedKnownSilentMs || sending < MovedNewSourceMs) return false;
                evidence = $"known_source_silent_ms={silent} new_source_ms={sending}";
                return true;
            }
        }

        /// <summary>Counts a refused message. Returns a line to log for the first one and then at most
        /// once per <see cref="LogIntervalMs"/>; otherwise null.</summary>
        public string Refused(bool sameAddress, bool connect, long nowMs)
        {
            lock (_gate)
            {
                Total++; _pending++;
                if (connect) _connects++;
                if (sameAddress) _sameAddress = true; else _otherAddress = true;
                return _lastLog.HasValue && nowMs - _lastLog.Value < LogIntervalMs ? null : Line(nowMs);
            }
        }

        /// <summary>The line for refusals not logged yet, or null.</summary>
        public string Flush(long nowMs) { lock (_gate) return _pending == 0 ? null : Line(nowMs); }

        string Line(long nowMs)
        {
            // A real move leaves the known source silent; someone else's packets do not.
            string silent = _lastFromKnown.HasValue ? (nowMs - _lastFromKnown.Value).ToString() : "never_sent";
            string address = _sameAddress && _otherAddress ? "mixed" : _sameAddress ? "same" : "different";
            string line = $"dropped={_pending} total={Total} connects={_connects} address={address} known_source_silent_ms={silent}";
            _lastLog = nowMs; _pending = _connects = 0; _sameAddress = _otherAddress = false;
            return line;
        }
    }
}
