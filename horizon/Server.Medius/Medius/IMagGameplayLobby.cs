using System;
using System.Threading.Tasks;
using RT.Models.MAG;

namespace Server.Medius
{
    public interface IMagGameplayLobby
    {
        bool UsesFactionMatchmaking { get; }
        bool SupportsLoadoutLayoutChanges { get; }
        MagServerStatusResponse Status(int transactionId);
        void QueueJoin(MagMlsSession session, MagJoinGameRequest request, Action<MagPluginClientMessage> send,
            Func<bool> connected, Action<MagCharacterRecord> notify = null);
        void CancelQueuedJoin(MagMlsSession session);
        void ArmoryLoadoutCommitted(string account, uint character);
        Task<MagJoinGameResponse> JoinAsync(MagMlsSession session, MagJoinGameRequest request, Action<MagCharacterRecord> notify = null);
        /// <summary>What this lobby offers a faction for a lobby game type, for 2.12's Multiqueue. Only the local
        /// worlds answer it; the registry serves the v1.0 protocol, which has no Multiqueue.</summary>
        MagModeOffer Offer(int gameType, byte faction) => new MagModeOffer(MagModeAvailability.NotServed);
        /// <summary>The faction of a session's selected character, or null when it cannot be read.</summary>
        byte? SavedFaction(MagMlsSession session) => null;
    }
    public sealed partial class LocalDmeHost : IMagGameplayLobby { }
}
