using System;
using System.Collections.Generic;
using System.Linq;

namespace Server.Medius
{
    public sealed partial class LocalDmeHost
    {
        /// <summary>The worker offers a refused reward again every second at least. It is logged once in this time per character and match.</summary>
        static readonly TimeSpan RefusedRewardLogInterval = TimeSpan.FromMinutes(5);
        // When the next refusal for each character and match is logged. Used only while _rewardAcknowledgements is held.
        readonly Dictionary<(string account, uint character, string match), DateTime> _nextRefusedRewardLog =
            new Dictionary<(string, uint, string), DateTime>();
        DateTime _nextBlockedRewardsLog;
        // The rewards refused within the last second of a backlog. Used like the table above.
        readonly HashSet<string> _justRefusedRewards = new HashSet<string>(StringComparer.Ordinal);
        DateTime _nextRefusedRewardTry;

        /// <summary>Why this reward cannot belong to the admission it names, or null when it can.</summary>
        string AdmissionRefusal(GameplayReward reward, Reservation owner)
        {
            if (reward.WorldId != (uint)World.WorldId || reward.PlayerId != (ushort)owner.Client.DmeId ||
                reward.AccountId != owner.Account || reward.CharacterId != owner.CharacterId) return "admission-identity-mismatch";
            if (reward.Kind == MagProgressionCatalog.VehicleDestroyed &&
                (!owner.VehicleDestroyedEnabled || reward.Frago == true && !owner.VehicleDestroyedFragoEnabled))
                return "vehicle-destruction-disabled-at-admission";
            if (reward.Kind == MagProgressionCatalog.RepairRewardKind && !owner.RepairRewardsEnabled) return "repair-rewards-disabled-at-admission";
            if (reward.Kind == MagProgressionCatalog.AssistRewardKind &&
                (!owner.AssistRewardsEnabled || reward.Frago == true && !owner.AssistFragoBonusEnabled)) return "assist-rewards-disabled-at-admission";
            if (MagProgressionCatalog.IsExtendedObjectiveRewardKind(reward.Kind) && !owner.ExtendedObjectiveRewardsEnabled)
                return "extended-objectives-disabled-at-admission";
            if (reward.Frago == true && MagProgressionCatalog.IsFragoSupportKind(reward.Kind) && !owner.FragoActionBonusEnabled)
                return "frago-support-disabled-at-admission";
            if (reward.Frago == true && MagProgressionCatalog.IsFragoObjectiveKind(reward.Kind) && !owner.FragoObjectiveBonusEnabled)
                return "frago-objectives-disabled-at-admission";
            return null;
        }

        void LogRefusedReward(GameplayReward reward, Reservation owner, string reason)
        {
            var now = DateTime.UtcNow;
            var key = (owner.Account, owner.CharacterId, reward.MatchId);
            if (_nextRefusedRewardLog.TryGetValue(key, out var next) && now < next) return;
            foreach (var past in _nextRefusedRewardLog.Where(entry => entry.Value <= now).Select(entry => entry.Key).ToList())
                _nextRefusedRewardLog.Remove(past);
            _nextRefusedRewardLog[key] = now + RefusedRewardLogInterval;
            Logger.Error($"Gameplay reward not committed: {StreamScope} player={owner.Client.DmeId} character={owner.CharacterId} " +
                $"match={reward.MatchId} reward={reward.RewardId} kind={reward.Kind} reason={reason}; this character's later rewards of the match wait behind it");
        }

        /// <summary>The worker shares out its list among the characters and matches that wait, so 32 of those must be
        /// stuck before no other reward can be settled. An older worker lists its oldest rewards: one is enough there.</summary>
        void LogBlockedRewards(int characters, int unknown)
        {
            var now = DateTime.UtcNow;
            if (now < _nextBlockedRewardsLog) return;
            _nextBlockedRewardsLog = now + RefusedRewardLogInterval;
            Logger.Error($"Gameplay rewards blocked: {StreamScope} all {RewardsPerReply} rewards the worker lists are refused, so no later one " +
                $"is stored: refused_characters={characters} unknown_owners={unknown}");
        }
    }
}
