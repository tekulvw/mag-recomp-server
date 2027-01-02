using System;
using System.IO;
using System.Linq;
using System.Threading.Tasks;

namespace Server.Medius
{
    public sealed partial class LocalDmeHost
    {
        Task _careerWorker = Task.CompletedTask;

        // Startup discovery and workers without the capability keep the old schema.
        object ReceiptPoll()
        {
            lock (_gate)
            {
                if (_options.GameplayProtocol == 1793 && _store.CareerStatisticsEnabled && _admissionCapabilities.CareerStatistics)
                    return new { v = 2, request_id = Id(), op = "hello", career_statistics = true };
                return new { v = 2, request_id = Id(), op = "hello" };
            }
        }

        // One batch in flight per world. While storage stalls the worker keeps
        // the latest version per match. Never enqueue a chain of waiting tasks
        // or acquire the admission, XP or receipt semaphores for these writes.
        void ScheduleStatistics(GameplayBridgeResponse reply)
        {
            lock (_gate)
            {
                if (_disposed || !_careerWorker.IsCompleted) return;
                var batch = reply.Rewards.Where(r => r.Statistics != null).ToArray();
                _careerWorker = Task.Run(async () =>
                {
                    try
                    {
                        foreach (var reward in batch)
                        {
                            Reservation owner;
                            lock (_gate)
                            {
                                if (_disposed) return;
                                if (!_rewardOwners.TryGetValue(reward.ReservationId, out owner) ||
                                    AdmissionRefusal(reward, owner) != null) continue;
                            }
                            string key = $"world-{reward.WorldId}-{reward.MatchId}";
                            ProgressionRewardOutcome result;
                            try { result = _store.ApplyStatistics(owner.Account, owner.CharacterId, key, reward.Statistics, owner.AdmittedAt); }
                            catch (Exception error) when (error is InvalidDataException or CharacterStoreConflictException)
                            {
                                Logger.Warn($"Gameplay career statistics row deferred error={error.GetType().Name}");
                                continue;
                            }
                            bool retire = result.Reason is LocalCharacterStore.PrunedStatistics or "character-not-owned";
                            if (!retire && result.Result != RT.Models.MAG.MagNetResult.Success) continue;
                            var ack = await _bridge.RequestProgressionAsync(new {
                                v = 2, request_id = Id(), op = "progression_committed", reservation_id = owner.Id,
                                world_id = reward.WorldId, player_id = reward.PlayerId, reward_id = reward.RewardId,
                                progression = new { experience = 0, level = 1, skill_points = 0 }, match_experience = 0
                            });
                            lock (_gate)
                            {
                                if (_disposed) return;
                                if (!Route(ack)) break;
                                if (ack.LoadoutSelections.Count > 0) _selectionRetry = true;
                            }
                            if (retire) Logger.Info($"Gameplay career statistics retired reason={result.Reason}");
                            else Logger.Info($"Gameplay career statistics committed mode={reward.Statistics.Mode} counters={reward.Statistics.Values.Count} duplicate={result.Duplicate}");
                        }
                    }
                    catch (Exception error)
                    {
                        Logger.Warn($"Gameplay career statistics deferred error={error.GetType().Name}");
                    }
                    finally { lock (_gate) _rewardRetry = true; }
                });
            }
        }
    }
}
