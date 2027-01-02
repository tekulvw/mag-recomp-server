using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace Server.Medius
{
    public sealed partial class LocalDmeHost
    {
        // Whom each admission belonged to, by reservation ID. A reward names only its reservation, and it
        // may arrive after that player left, so an entry outlives its reservation. It is dropped when
        // nothing can name it any more:
        // - the worker acknowledged the release (or refused it for longer than it keeps an idle player);
        // - the retention below has passed since. The worker can still create a reward for a player who
        //   left, but only from a heal that was already running, and only for four minutes after that heal
        //   began (DEPARTED_HEALER_CREDIT in gameplay/src/progression.rs, which must stay the shorter one);
        // - after that, the worker listed every reward it still holds and none of them is for this player.
        // A reservation ID is never used again, so a dropped entry cannot be mistaken for another player's.
        readonly Dictionary<string, Reservation> _rewardOwners = new Dictionary<string, Reservation>(StringComparer.Ordinal);
        TimeSpan _rewardOwnerRetention = TimeSpan.FromMinutes(5);
        DateTime _nextRewardOwnerCheck;
        DateTime _nextRewardOwnerHoldLog;
        DateTime _nextUnknownRewardOwnerLog;
        Task _rewardOwnerWorker = Task.CompletedTask;

        /// <summary>Only a worker whose rewards stay unsettled can fill this: entries leave it within minutes otherwise.</summary>
        const int MaximumRewardOwners = 4096;
        /// <summary>The worker lists at most this many rewards in one reply. A short poll is complete unless the statistics byte limit cut it short.
        /// Must equal MAX_REWARD_BATCH in gameplay/src/progression.rs.</summary>
        const int RewardsPerReply = 32;

        // Called with _gate held, before an admission adds its owners.
        bool HasRewardOwnerCapacity(int members)
        {
            if (_rewardOwners.Count + members <= MaximumRewardOwners) return true;
            var now = DateTime.UtcNow;
            if (now >= _nextRewardOwnerHoldLog)
            {
                _nextRewardOwnerHoldLog = now.AddSeconds(30);
                Logger.Warn($"Gameplay join held: reason=reward_owner_capacity {StreamScope} owners={_rewardOwners.Count} " +
                    $"released={_rewardOwners.Values.Count(r => r.ReleaseSettled != null)} live={_reservations.Count} pending_releases={_pendingReleases.Count}");
            }
            return false;
        }

        // Called with _gate held. The worker offers such a reward again every second at least.
        void LogUnknownRewardOwners(List<string> reservations)
        {
            var now = DateTime.UtcNow;
            if (reservations.Count == 0 || now < _nextUnknownRewardOwnerLog) return;
            _nextUnknownRewardOwnerLog = now + RefusedRewardLogInterval;
            Logger.Error($"Gameplay reward rejected: {StreamScope} rewards={reservations.Count} unknown owner reservation={reservations[0]}");
        }

        // Called with _gate held from world maintenance.
        void ScheduleRewardOwnerCheck(DateTime now)
        {
            if (now < _nextRewardOwnerCheck || !_rewardOwnerWorker.IsCompleted) return;
            _nextRewardOwnerCheck = now + _rewardOwnerRetention / 10;
            var due = _rewardOwners.Values.Where(r => r.ReleaseSettled + _rewardOwnerRetention <= now).ToArray();
            if (due.Length > 0) _rewardOwnerWorker = Task.Run(() => ForgetRewardOwnersAsync(due));
        }

        async Task ForgetRewardOwnersAsync(Reservation[] due)
        {
            var reply = await _bridge.RequestProgressionAsync(ReceiptPoll());
            lock (_gate)
            {
                // Without an answer nothing is known about the worker's rewards; a later check asks again.
                if (_disposed || !Route(reply)) return;
                // Settle what it lists through the usual paths rather than here.
                if (reply.LoadoutSelections.Count > 0) _selectionRetry = true;
                if (reply.Rewards.Count > 0) _rewardRetry = true;
                if (reply.MoreStatistics || reply.Rewards.Count >= RewardsPerReply) return;
                var waiting = reply.Rewards.Select(reward => reward.ReservationId).ToHashSet(StringComparer.Ordinal);
                foreach (var owner in due.Where(owner => !waiting.Contains(owner.Id))) _rewardOwners.Remove(owner.Id);
            }
        }
    }
}
