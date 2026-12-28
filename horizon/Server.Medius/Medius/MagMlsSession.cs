using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using RT.Models;
using RT.Models.MAG;

namespace Server.Medius
{
    public sealed partial class MagMlsSession
    {
        public uint WireProtocolVersion { get; } = Program.Settings.MagProtocolVersion;
        public enum SessionState { Unbound, Bound, Accepted, TransportReady, ProtocolSent, Ready }
        public SessionState State { get; private set; }
        public bool IsBound => State != SessionState.Unbound;
        public int ApplicationId { get; private set; }
        public uint AccountId { get; private set; }
        public string AuthenticatedAccount { get; private set; }
        public uint CharacterId { get; private set; }
        public LocalCharacterStore CharacterStore { get; set; }
        public string StorageStatus { get; private set; } = "inactive";
        public Action<string, uint> LoadoutCommitted { get; set; }
        public Func<bool> CanDeleteLoadout { get; set; }
        public string LoadoutRefreshStatus { get; private set; } = "inactive";
        // Under 1793 the client signs in again on MLS (0x0036) before its main menu continues.
        public MagPortalTicketPolicy PortalTickets { get; set; }
        public bool DevelopmentAuthEnabled { get; set; }
        public string PortalTicketStatus { get; private set; } = "inactive";
        private readonly MagPortalTicketAssembly _portalTicket = new MagPortalTicketAssembly();
        public string SessionKey { get; private set; }
        private MagLoginRegistry _registry;
        private string _channelId;
        private DateTime _lastActivity;
        public bool TryBind(RT_MSG_CLIENT_CONNECT_TCP connect, MagLoginRegistry registry, string channelId, DateTime now)
        {
            if (IsBound || registry == null || !registry.TryBind(connect.AccessToken, connect.SessionKey, connect.AppId,
                connect.TargetWorldId, channelId, now, out var ticket)) return false;
            ApplicationId = ticket.ApplicationId; AccountId = ticket.AccountId; AuthenticatedAccount = ticket.AuthenticatedAccount;
            CharacterId = ticket.CharacterId; SessionKey = ticket.SessionKey;
            _registry = registry; _channelId = channelId; State = SessionState.Bound; _lastActivity = now; return true;
        }
        public bool Accept(DateTime now)
        { if (State != SessionState.Bound) return false; State = SessionState.Accepted; ObserveActivity(now); return true; }
        public bool CompleteTransport(DateTime now)
        { if (State != SessionState.Accepted) return false; State = SessionState.TransportReady; ObserveActivity(now); return true; }
        public void ObserveActivity(DateTime now)
        { if (IsBound && _registry.Touch(_channelId, now)) _lastActivity = now; }
        public bool IsExpired(DateTime now) => IsBound && (now - _lastActivity).TotalSeconds >= 120;
        public enum Unlocks212State { None, Read, Unreadable }
        /// <summary>Whether this session's 2.12 Unlocks (0x0257) arrived and could be read.</summary>
        public Unlocks212State Unlocks212 { get; private set; }
        /// <summary>The product indices the session's last readable 0x0257 named owned, or null. Nothing
        /// else of that message is kept.</summary>
        public IReadOnlySet<int> OwnedProducts212 { get; private set; }
        /// <summary>How many times this 2.12 session's own MLS sign-in (0x0036) was accepted.</summary>
        public int SignIns212 { get; private set; }
        /// <summary>The Deploy queue flags this session was last sent (<see cref="MagV212QueueControls"/>).</summary>
        public MagV212QueueControls.SessionState QueueControls212 { get; } = new MagV212QueueControls.SessionState();
        // Why the last plugin message went unanswered before reaching a handler, or null.
        public string LastRefusal { get; private set; }
        // The first bytes of an unanswered message as hex, so a capture can name it; credentials,
        // 2.12 player identities and long unknown bodies are redacted (see MagPayloadLog).
        public string PayloadHead(byte[] payload, int limit = 64) => MagPayloadLog.Describe(ApplicationId, payload, limit, WireProtocolVersion);
        public IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> HandleMany(RT_MSG_CLIENT_APP_TO_PLUGIN envelope, DateTime now)
        {
            LastRefusal = null;
            if (!IsBound || IsExpired(now) || !envelope.IsValid) return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
            if (!MagPluginRouting.IsClientPluginId(ApplicationId, envelope.PluginId))
            { LastRefusal = $"unexpected-plugin-id={envelope.PluginId}"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
            if (WireProtocolVersion != 1793 && MagRetailClanCodec.TryReadClanType(envelope.Payload, ApplicationId, out var clanType))
                return HandleClan(envelope.Payload, clanType, now);
            if (WireProtocolVersion == 1793 && ApplicationId == 20231 && envelope.Payload.Length >= 3 &&
                envelope.Payload[0] == (MagClan212Codec.RequestMessageType >> 8) && envelope.Payload[1] == (MagClan212Codec.RequestMessageType & 0xff))
                return HandleClan212(envelope.Payload, now);
            if (WireProtocolVersion == 1793 && ApplicationId == 20231)
            {
                var early = Handle212Only(envelope.Payload, now);
                if (early != null) return early;
            }
            if (!MagPluginRouting.TryParseClient(envelope.Payload, ApplicationId, WireProtocolVersion, out var message))
            { LastRefusal = "unknown-or-malformed-type"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
            if (message is MagHello && State == SessionState.TransportReady)
            {
                State = SessionState.ProtocolSent; ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(new MagProtocolInfo { ProtocolVersion = WireProtocolVersion, BuildNumber = 0 }, ApplicationId, WireProtocolVersion) };
            }
            if (message is MagProtocolInfo protocol && State == SessionState.ProtocolSent && protocol.ProtocolVersion == WireProtocolVersion)
                State = SessionState.Ready;
            if (message is MagKeepAlive && ApplicationId == 20231 && State == SessionState.Ready)
            {
                ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(new MagKeepAlive(), ApplicationId, WireProtocolVersion) };
            }
            if (message is MagRetailNpAuthenticateRequest signIn && ApplicationId == 20231 && WireProtocolVersion == 1793 && State == SessionState.Ready)
                return AuthenticateBoundAccount(signIn, now);
            if (message is MagRetailAccountLogoutRequest logout && ApplicationId == 20231 && State == SessionState.Ready)
            {
                // The launcher logs out just before it hands off to the engine, whose own login
                // follows on a fresh ticket. Acknowledge only: the launcher still sends keepalives
                // on this channel until it closes, and the channel close releases the ticket.
                StorageStatus = "account-logout-acknowledged";
                ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(new MagRetailAccountLogoutResponse { TransactionId = logout.TransactionId, Success = true }, ApplicationId, WireProtocolVersion) };
            }
            if (message is MagTrainingCompletedRequest && ApplicationId == 20231 && WireProtocolVersion == 1793 && State == SessionState.Ready &&
                CharacterStore?.TrainingCompletionCatalog?.QualifiedFor1793 != true)
            {
                // 1740 answers a completed training with the rewarded record (0x024F). Without a Training rule
                // bound to the 2.12 character profile, no reward or completion flag is granted; the client
                // still gets an explicit answer: its unchanged record as the 1793 notification (0x0267).
                // With the 2.12 character profile's catalog, the 1740 handler below rewards it and answers 0x0267.
                ObserveActivity(now);
                try
                {
                    var character = CharacterStore == null || CharacterId == 0 || !MagDevelopmentAccountPolicy.ValidAccount(AuthenticatedAccount) ? null
                        : CharacterStore.ReadForAccount(AuthenticatedAccount).SingleOrDefault(row => row.Id == CharacterId);
                    if (character == null) { StorageStatus = "training-identity-or-store-unavailable"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                    StorageStatus = "training-not-rewarded-catalog-not-qualified-for-1793";
                    return new[] { MagPluginRouting.ToMlsClient(new MagCharacterRecordNotification { Record = character.ToRecord() }, ApplicationId, WireProtocolVersion) };
                }
                catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
                { StorageStatus = "training-storage-error-no-success"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
            }
            if (message is MagTrainingCompletedRequest && ApplicationId == 20231 && State == SessionState.Ready)
            {
                try
                {
                    if (CharacterStore == null || CharacterId == 0 || !MagDevelopmentAccountPolicy.ValidAccount(AuthenticatedAccount))
                        StorageStatus = "training-identity-or-store-unavailable";
                    else
                    {
                        var outcome = CharacterStore.CompleteTrainingForAccount(AuthenticatedAccount, CharacterId);
                        StorageStatus = outcome.Reason;
                        if (outcome.Result == MagNetResult.Success)
                        {
                            ObserveActivity(now);
                            return new[] { MagPluginRouting.ToMlsClient(new MagCharacterRecordNotification { Record = outcome.Record }, ApplicationId, WireProtocolVersion) };
                        }
                    }
                }
                catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
                { StorageStatus = "training-storage-error-no-success"; }
                ObserveActivity(now);
                return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
            }
            if (State == SessionState.Ready && (message is MagPurchaseSkillRequest || (message is MagPurchaseSkill212Request && WireProtocolVersion == 1793)))
            {
                // 1793 sends a signed 16-bit ordinal; the store accepts 0..127 with a v1.0 table and 0..159 with the 2.12 one.
                int skillId = message is MagPurchaseSkillRequest legacyPurchase ? legacyPurchase.SkillId : ((MagPurchaseSkill212Request)message).SkillId;
                var response = new MagPurchaseSkillResponse();
                try
                {
                    if (CharacterStore != null && CharacterId != 0 && MagDevelopmentAccountPolicy.ValidAccount(AuthenticatedAccount))
                    {
                        var outcome = CharacterStore.PurchaseSkillForAccount(AuthenticatedAccount, CharacterId, skillId);
                        StorageStatus = outcome.Reason;
                        var character = CharacterStore.ReadForAccount(AuthenticatedAccount).SingleOrDefault(row => row.Id == CharacterId);
                        if (character != null)
                        {
                            response.Record = character.ToRecord();
                            response.Success = outcome.Result == MagNetResult.Success;
                        }
                    }
                    else StorageStatus = "skill-identity-or-store-unavailable";
                }
                catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
                { StorageStatus = "skill-storage-error-no-success"; }
                ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(response, ApplicationId, WireProtocolVersion) };
            }
            if (message is MagRetailSkillRespecRequest && ApplicationId == 20231 && State == SessionState.Ready)
            {
                // Every request is answered: a refusal is a bare failure bit, which the client reads without a record.
                var response = new MagRetailSkillRespecResponse();
                try
                {
                    if (CharacterStore != null && CharacterId != 0 && MagDevelopmentAccountPolicy.ValidAccount(AuthenticatedAccount))
                    {
                        var outcome = CharacterStore.RespecSkillsForAccount(AuthenticatedAccount, CharacterId);
                        StorageStatus = outcome.Result == MagNetResult.Success
                            ? $"{outcome.Reason}/fee={outcome.Fee}/refunded={outcome.RefundedSkillPoints}" : outcome.Reason;
                        if (outcome.Result == MagNetResult.Success)
                        {
                            response.Success = true; response.Record = outcome.Record;
                            // The kits were rebuilt: a character already in a match gets them as after an Armory edit.
                            LoadoutRefreshStatus = "not-scheduled";
                            if (LoadoutCommitted != null)
                            {
                                try { LoadoutCommitted(AuthenticatedAccount, CharacterId); LoadoutRefreshStatus = "notified"; }
                                catch (Exception) { LoadoutRefreshStatus = "notification-failed-after-commit"; }
                            }
                        }
                    }
                    else StorageStatus = "respec-identity-or-store-unavailable";
                }
                catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
                { StorageStatus = "respec-storage-error-no-success"; }
                ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(response, ApplicationId, WireProtocolVersion) };
            }
            if (message is MagRetailNominationsUpdate nominations && State == SessionState.Ready)
            {
                // The client sends its volunteer preference and then its join request without
                // waiting, so this commits synchronously. A 2.12 client compares its next choice with the
                // record it holds, never updates that record itself and sends nothing when both agree. It
                // therefore gets its saved record back, or it could not take a change back.
                var replies = Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
                try
                {
                    if (CharacterStore == null || CharacterId == 0 || !MagDevelopmentAccountPolicy.ValidAccount(AuthenticatedAccount))
                        StorageStatus = "nominations-identity-or-store-unavailable";
                    else
                    {
                        var outcome = CharacterStore.SaveNominationsForAccount(AuthenticatedAccount, CharacterId, nominations.Nominations);
                        StorageStatus = outcome.Reason;
                        if (outcome.Result == MagNetResult.Success && WireProtocolVersion == 1793)
                            replies = SavedRecord();
                    }
                }
                catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
                { StorageStatus = "nominations-storage-error"; }
                StorageStatus += $"=0x{nominations.Nominations:x2}"; // The MLS log line shows the bits received.
                ObserveActivity(now);
                return replies;
            }
            if (message is MagCharacterDataRequest lookup && State == SessionState.Ready)
            {
                // Lobby player cards may describe any player, so the lookup spans the whole store.
                // Every request is answered: a missing character or unreadable store gets a failure
                // carrying the codec's default (cleared) record, because silence leaves the card waiting.
                var response = new MagCharacterDataResponse { TransactionId = lookup.TransactionId, RequestId = lookup.RequestId };
                try
                {
                    var character = CharacterStore == null ? null :
                        FindCharacter(CharacterStore.ReadAll(), lookup, id => id == CharacterId || _registry?.IsAccountOnline(id, now) == true);
                    if (character != null)
                    {
                        response.Record = character.ToRecord(); response.Success = true;
                        StorageStatus = "character-data-served";
                    }
                    else StorageStatus = CharacterStore == null ? "character-data-store-unavailable" : "character-data-not-found";
                }
                catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
                { StorageStatus = "character-data-storage-error"; }
                ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(response, ApplicationId, WireProtocolVersion) };
            }
            if (message is MagRetailPlayerOnlineRequest online && State == SessionState.Ready)
            {
                // A player card asks whether the account it shows is online and waits for this
                // answer; every request is answered, offline included, so the card never times out.
                bool isOnline = online.AccountId != 0 && (online.AccountId == AccountId || _registry.IsAccountOnline(online.AccountId, now));
                StorageStatus = $"player-online={(isOnline ? "yes" : "no")}/account={online.AccountId}/session={AccountId}";
                ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(new MagRetailPlayerOnlineResponse { AccountId = online.AccountId, Online = isOnline }, ApplicationId, WireProtocolVersion) };
            }
            if (message is MagRetailPlayerGameInfoRequest gameInfo && State == SessionState.Ready)
            {
                // Only the "not in a game" answer is fully specified (the in-game fields include two
                // values of unknown meaning), so every account is reported as not in a game.
                StorageStatus = $"player-game-info-not-in-game/account={gameInfo.AccountId}/session={AccountId}";
                ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(MagRetailPlayerGameInfoResponse.NotInGame(gameInfo.AccountId), ApplicationId, WireProtocolVersion) };
            }
            if (State == SessionState.Ready && message is (MagLoadoutUpdateRequest or MagRetailLoadoutDeleteRequest))
            {
                LoadoutRefreshStatus = "not-scheduled";
                bool success = false;
                bool deleting = message is MagRetailLoadoutDeleteRequest;
                try
                {
                    if (deleting && CanDeleteLoadout?.Invoke() != true)
                        StorageStatus = "loadout-layout-capability-unavailable";
                    else if (CharacterStore != null && CharacterId != 0 && MagDevelopmentAccountPolicy.ValidAccount(AuthenticatedAccount))
                    {
                        var outcome = message switch
                        {
                            MagLoadoutUpdateRequest update => CharacterStore.SaveLoadoutForAccount(AuthenticatedAccount, CharacterId, update.LoadoutIndex, update.Loadout),
                            MagRetailLoadoutDeleteRequest delete => CharacterStore.DeleteLoadoutForAccount(AuthenticatedAccount, CharacterId, delete.LoadoutIndex),
                            _ => throw new InvalidOperationException("Invalid Armory operation.")
                        };
                        success = outcome.Result == MagNetResult.Success; StorageStatus = outcome.Reason;
                    }
                    else StorageStatus = "loadout-identity-or-store-unavailable";
                }
                catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
                { StorageStatus = "loadout-storage-error-no-success"; }
                if (success && LoadoutCommitted != null)
                {
                    // A refresh failure after a durable edit cannot reverse its native response.
                    try { LoadoutCommitted(AuthenticatedAccount, CharacterId); LoadoutRefreshStatus = "notified"; }
                    catch (Exception) { LoadoutRefreshStatus = "notification-failed-after-commit"; }
                }
                ObserveActivity(now);
                MagMessage response = deleting
                    ? new MagRetailLoadoutDeleteResponse { Success = success }
                    : new MagLoadoutUpdateResponse { Success = success };
                return new[] { MagPluginRouting.ToMlsClient(response, ApplicationId, WireProtocolVersion) };
            }
            ObserveActivity(now); return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
        }
        // The session's own character as saved now, in the record notification. The save it follows has
        // succeeded already, so an unreadable store only leaves the client's record as it was.
        private RT_MSG_SERVER_PLUGIN_TO_APP[] SavedRecord()
        {
            try
            {
                var character = CharacterStore.ReadForAccount(AuthenticatedAccount).SingleOrDefault(row => row.Id == CharacterId);
                if (character != null)
                    return new[] { MagPluginRouting.ToMlsClient(new MagCharacterRecordNotification { Record = character.ToRecord() }, ApplicationId, WireProtocolVersion) };
            }
            catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException) { }
            StorageStatus += "/record-not-sent";
            return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
        }
        // 1793 messages with no 1740 counterpart in this handler, sent right after the MLS sign-in.
        // Null means "not one of these"; the caller continues with the shared codec.
        private IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> Handle212Only(byte[] payload, DateTime now)
        {
            if (payload.Length < 2) return null;
            ushort wire = (ushort)((payload[0] << 8) | payload[1]);
            if (MagEconomy212Codec.RequestType(payload, ApplicationId, WireProtocolVersion) is ushort economy)
                return HandleEconomy212(payload, economy, now);
            if (wire == MagWallet212Codec.RequestMessageType)
            {
                if (State != SessionState.Ready) { LastRefusal = "wallet-before-ready"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                if (!MagWallet212Codec.IsRetrieveRequest(payload, ApplicationId, WireProtocolVersion))
                { LastRefusal = "malformed-wallet-request"; ObserveActivity(now); return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                // The client waits for this answer (it logs out after 45 s without one). No wallet or
                // currency exists on this server, so the answer is a successful, all-zero wallet.
                StorageStatus = "wallet-empty";
                ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(MagWallet212Codec.SerializeRetrieveResponse(true, new uint[MagWallet212Codec.ValueCount],
                    ApplicationId, WireProtocolVersion), ApplicationId) };
            }
            if (wire == 0x0263)
            {
                if (State != SessionState.Ready) { LastRefusal = "server-status-before-ready"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                if (!MagMessageCodec.TryParseForProtocol(payload, ApplicationId, WireProtocolVersion, out var parsed) || parsed is not MagServerStatus212Request status)
                { LastRefusal = "malformed-server-status-request"; ObserveActivity(now); return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                // 1740 answers from the gameplay lobby; a 1793 profile has none, so the answer is an
                // explicit empty status: every counter zero and every queue control cleared.
                StorageStatus = "server-status-empty-no-lobby";
                ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(new MagServerStatus212Response { TransactionId = status.TransactionId },
                    ApplicationId, WireProtocolVersion) };
            }
            if (wire == 0x0012 || wire == 0x0015)
            {
                bool join = wire == 0x0012;
                if (State != SessionState.Ready) { LastRefusal = join ? "queue-join-before-ready" : "queue-cancel-before-ready"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                if (!MagMessageCodec.TryParseForProtocol(payload, ApplicationId, WireProtocolVersion, out var queueMessage) ||
                    (join ? queueMessage is not MagJoinGame212Request : queueMessage is not MagCancelJoin212Request))
                { LastRefusal = join ? "malformed-queue-join" : "malformed-queue-cancel"; ObserveActivity(now); return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                ObserveActivity(now);
                if (!join)
                {
                    // 1740 answers a cancel with nothing, and nothing is ever queued here.
                    StorageStatus = $"queue-cancel-nothing-queued/party={((MagCancelJoin212Request)queueMessage).PartyId}";
                    return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
                }
                // A 1793 profile has no gameplay lobby or worlds, so every join is refused at once the
                // way 1740 refuses one it cannot place: a join response with no endpoint. A join by mode (kind 1)
                // is told that its queue is disabled; any other kind gets the generic refusal.
                var request = (MagJoinGame212Request)queueMessage;
                StorageStatus = $"queue-join-refused-no-lobby/kind={request.Kind}/mask=0x{request.Value0:x}/party={request.PartyId}";
                return new[] { MagPluginRouting.ToMlsClient(new MagJoinGame212Response { TransactionId = request.TransactionId,
                        Result = (sbyte)(request.Kind == 1 ? MagJoinResult212.QueueDisabled : MagJoinResult212.Failed) },
                    ApplicationId, WireProtocolVersion) };
            }
            if (wire == MagUnlocks212Codec.MessageType)
            {
                // NetMessageUnlocks, new in 2.12, sent once after sign-in: the client's own product-table
                // indices it considers owned (A) or title-matched (B). The client registers no reply and the
                // server answers none. Item ownership is never decided from these lists: every product's items
                // count as owned for every character (see MagLoadoutCatalog.GrantsForFaction). Only the owned
                // indices are kept, for the DLC join guard (MagV212DlcJoinGuard); the identity tail is never
                // read, kept or logged.
                if (State != SessionState.Ready) LastRefusal = "unlocks-before-ready";
                else if (MagUnlocks212Codec.TryParse(payload, out var lists, out string failure))
                {
                    OwnedProducts212 = new HashSet<int>(lists.Owned);
                    Unlocks212 = Unlocks212State.Read;
                    StorageStatus = $"unlocks-received-no-reply/owned={lists.Owned.Length}/title={lists.Title.Length}/all-products-owned";
                }
                else
                {
                    // The session has no owned set, even when the owned list itself was well formed: a rest that
                    // does not fit means an unknown layout, where a missing index is no proof of a missing pack.
                    OwnedProducts212 = null;
                    Unlocks212 = Unlocks212State.Unreadable;
                    StorageStatus = $"unlocks-unreadable-no-reply/bytes={payload.Length}/reason={failure}/all-products-owned";
                }
                ObserveActivity(now);
                return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
            }
            return null;
        }
        // The 1793 client repeats its NP sign-in on MLS after the protocol exchange and waits for the
        // answer (about 30 s, then it logs out) before its clan queries and main menu. The connection
        // is already bound to an account by its MAS login ticket, so the sign-in only has to name that
        // same account; it is verified as MAS verifies it, without claiming a second portal session.
        // Every final chunk is answered, a refusal with the success bit clear, so the client never waits.
        private IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> AuthenticateBoundAccount(MagRetailNpAuthenticateRequest request, DateTime now)
        {
            ObserveActivity(now);
            string account = null;
            if (PortalTickets != null)
            {
                var outcome = PortalTickets.Authenticate(_portalTicket, request, null, now);
                PortalTicketStatus = outcome.Reason.Code();
                if (outcome.Reason == MagPortalTicketReason.Pending) { StorageStatus = "np-auth-pending"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                if (!outcome.Accepted)
                {
                    StorageStatus = "np-auth-ticket-refused";
                    var refusal = MagPortalTicketPolicy.RefusalReply(request, outcome);
                    return refusal == null ? Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>()
                        : new[] { MagPluginRouting.ToMlsClient(refusal, ApplicationId, WireProtocolVersion) };
                }
                account = outcome.Account;
            }
            else if (DevelopmentAuthEnabled)
            {
                if (!request.LastMessage) { StorageStatus = "np-auth-pending"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                account = MagDevelopmentAccountPolicy.Account(request);
            }
            bool success = account != null && account == AuthenticatedAccount;
            if (success) SignIns212++;
            StorageStatus = success ? "np-auth-bound-account" : account == null ? "np-auth-refused" : "np-auth-other-account";
            return new[] { MagPluginRouting.ToMlsClient(new MagRetailNpAuthenticateResponse { TransactionId = request.TransactionId, Success = success },
                ApplicationId, WireProtocolVersion) };
        }
        // 1793 clan queries (outer 0x01FD) with the 1740 semantics below: every account is in no clan
        // and has no invitations, and the events subscription (0x15, formerly 0x14) is acknowledged
        // with status 0. Other subtypes stay unanswered and are reported.
        private IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> HandleClan212(byte[] payload, DateTime now)
        {
            byte clanType = payload[2];
            if (State != SessionState.Ready)
            { LastRefusal = $"clan212-type={clanType:x2}-before-ready"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
            ObserveActivity(now);
            byte[] reply;
            switch (clanType)
            {
                case MagClan212Codec.GetClanListType when MagClan212Codec.TryParseGetClanListRequest(payload, ApplicationId, WireProtocolVersion, out var listId, out var listAccount):
                    StorageStatus = listAccount == AccountId ? "clan-list-no-clans" : $"clan-list-no-clans-other-account={listAccount}/session={AccountId}";
                    reply = MagClan212Codec.SerializeNoClansResponse(listId, ApplicationId, WireProtocolVersion);
                    break;
                case MagClan212Codec.GetInvitationsType when MagClan212Codec.TryParseGetInvitationsRequest(payload, ApplicationId, WireProtocolVersion, out var invitationsId, out _, out var invitationsAccount):
                    StorageStatus = invitationsAccount == AccountId ? "clan-invitations-none"
                        : $"clan-invitations-none-other-account={invitationsAccount}/session={AccountId}";
                    reply = MagClan212Codec.SerializeNoInvitationsResponse(invitationsId, ApplicationId, WireProtocolVersion);
                    break;
                case MagClan212Codec.SetEventsType when MagClan212Codec.TryParseSetEventsRequest(payload, ApplicationId, WireProtocolVersion, out var eventsId, out var enabled):
                    StorageStatus = $"clan-15-ack/enabled=0x{enabled:x2}";
                    reply = MagClan212Codec.SerializeSetEventsResponse(eventsId, 0, ApplicationId, WireProtocolVersion);
                    break;
                case MagClan212Codec.GetClanListType or MagClan212Codec.GetInvitationsType or MagClan212Codec.SetEventsType:
                    LastRefusal = $"malformed-clan212-type={clanType:x2}"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
                default:
                    LastRefusal = $"unhandled-clan212-type={clanType:x2}"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
            }
            return new[] { MagPluginRouting.ToMlsClient(reply, ApplicationId) };
        }
        // Retail clans are not implemented, so every account is in none. The Community screen asks for
        // the player's clan list before it shows anything (Friends included) and accepts "no results"
        // as success, then asks for clan invitations (none) and, at lobby entry, sends type 0x14 (acknowledged).
        // Other clan requests stay unanswered and are reported with their bytes.
        private IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> HandleClan(byte[] payload, byte clanType, DateTime now)
        {
            if (State != SessionState.Ready)
            { LastRefusal = $"clan-type={clanType:x2}-before-ready"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
            if (clanType == MagRetailClanCodec.GetInvitationsType)
            {
                // The Community refresh waits for this answer; with none it times out and hides Friends.
                if (!MagRetailClanCodec.TryParseGetInvitationsRequest(payload, ApplicationId, out var invitationsRequestId, out var invitationsAccountId))
                { LastRefusal = "malformed-clan-invitations-request"; ObserveActivity(now); return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                StorageStatus = invitationsAccountId == AccountId ? "clan-invitations-none"
                    : $"clan-invitations-none-other-account={invitationsAccountId}/session={AccountId}";
                ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(MagRetailClanCodec.SerializeNoInvitationsResponse(invitationsRequestId), ApplicationId) };
            }
            if (clanType == MagRetailClanCodec.LobbyEntryType)
            {
                if (!MagRetailClanCodec.TryParseLobbyEntryRequest(payload, ApplicationId, out var lobbyRequestId))
                { LastRefusal = "malformed-clan-14-request"; ObserveActivity(now); return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                StorageStatus = "clan-14-ack";
                ObserveActivity(now);
                return new[] { MagPluginRouting.ToMlsClient(MagRetailClanCodec.SerializeLobbyEntryAck(lobbyRequestId), ApplicationId) };
            }
            if (clanType != MagRetailClanCodec.GetClanListType)
            { LastRefusal = $"unhandled-clan-type={clanType:x2}"; ObserveActivity(now); return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
            if (!MagRetailClanCodec.TryParseGetClanListRequest(payload, ApplicationId, out var requestId, out var accountId))
            { LastRefusal = "malformed-clan-list-request"; ObserveActivity(now); return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
            // Another account's list is empty too, so a mismatch is only recorded.
            StorageStatus = accountId == AccountId ? "clan-list-no-clans" : $"clan-list-no-clans-other-account={accountId}/session={AccountId}";
            ObserveActivity(now);
            return new[] { MagPluginRouting.ToMlsClient(MagRetailClanCodec.SerializeNoClansResponse(requestId), ApplicationId) };
        }
        // Kind 2 names the character id (the id players see in a match); kind 1 names a character.
        // A name is the stored name first, else the one character whose display name it is, since
        // the in-match name of a linked character is its display name.
        /// <summary>A player card's character: by id, by stored name, else by the name other players see. Every
        /// character of an account shows the same online ID, so a display name that only one account holds
        /// names the character it is playing (<paramref name="online"/>), else its lowest slot.</summary>
        public static StoredCharacter FindCharacter(IReadOnlyList<StoredCharacter> characters, MagCharacterDataRequest lookup, Func<uint, bool> online)
        {
            if (lookup.QueryKind == 2) return lookup.AccountId == 0 ? null : characters.FirstOrDefault(row => row.Id == lookup.AccountId);
            if (lookup.QueryKind != 1 || string.IsNullOrEmpty(lookup.AccountName)) return null;
            var stored = characters.FirstOrDefault(row => row.Name == lookup.AccountName);
            if (stored != null) return stored;
            var shown = characters.Where(row => row.DisplayName() == lookup.AccountName).ToArray();
            if (shown.Length == 0 || shown.Select(row => row.Account).Distinct().Count() != 1) return null;
            return shown.FirstOrDefault(row => online(row.Id)) ?? shown.OrderBy(row => row.Slot).First();
        }
    }
}
