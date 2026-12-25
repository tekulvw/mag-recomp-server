using System;
using System.Collections.Concurrent;

namespace Server.Medius
{
    /// <summary>
    /// The channels whose removal is under way. A channel to be destroyed stays listed until its
    /// delayed close completes, and every tick finds it again; only the first request of each
    /// removal is let through, so it is queued, logged and closed once.
    /// </summary>
    public sealed class ChannelRemovalSchedule
    {
        private readonly ConcurrentDictionary<string, byte> _pending = new ConcurrentDictionary<string, byte>(StringComparer.Ordinal);

        /// <summary>True for the first request since the channel's last <see cref="End"/>.</summary>
        public bool TryBegin(string channelKey) => channelKey != null && _pending.TryAdd(channelKey, 0);

        /// <summary>The removal finished (the channel disconnected) or must be retried (it is still open).</summary>
        public void End(string channelKey) { if (channelKey != null) _pending.TryRemove(channelKey, out _); }

        public int Pending => _pending.Count;
    }
}
