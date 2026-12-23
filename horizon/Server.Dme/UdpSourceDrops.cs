namespace Server.Dme
{
    /// <summary>Counts one client's game messages the DME refused because they came from another UDP
    /// source than the one its CONNECT_AUX_UDP was accepted from, and words a rate-limited log line.
    /// A player whose router or load balancer moves them to a new source port stays refused: nothing in
    /// a datagram proves who sent it (docs/configured-world-registry.md, "A client whose UDP source changes"). The line never holds an address, a port,
    /// an account or a payload.</summary>
    public sealed class UdpSourceDrops
    {
        public const string LogPrefix = "DME UDP dropped from a changed source:";
        public const int LogIntervalMs = 10_000;

        readonly object _gate = new object();
        long? _lastFromKnown, _lastLog;
        long _pending, _connects;
        bool _sameAddress, _otherAddress;

        /// <summary>Messages refused since the client connected.</summary>
        public long Total { get; private set; }

        /// <summary>A game message came from the accepted source.</summary>
        public void FromKnownSource(long nowMs) { lock (_gate) _lastFromKnown = nowMs; }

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
