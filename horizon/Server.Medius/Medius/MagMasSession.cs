using System;
using System.IO;
using System.Collections.Generic;
using RT.Models;
using RT.Models.MAG;

namespace Server.Medius
{
    /// <summary>Isolated local MAS protocol session; no Medius account or PSN ticket validation.</summary>
    public sealed class MagMasSession : IMagPortalSession
    {
        public uint WireProtocolVersion { get; } = Program.Settings.MagProtocolVersion;
        public enum SessionState { AwaitingHello, ProtocolInfoSent, ProtocolAcknowledged, LocalDevelopmentAuthenticated, CharacterCreated, AccountLoginSent, CharacterDataSent }
        public SessionState State { get; private set; } = SessionState.AwaitingHello;
        public bool IsEstablished => State != SessionState.AwaitingHello;
        public bool DevelopmentAuthEnabled { get; set; } = false;
        public bool CharacterDataEnabled { get; set; }
        public bool AccountLoginEnabled { get; set; }
        public MagLoginRegistry LoginRegistry { get; set; }
        public bool CharacterStorageEnabled { get; set; }
        public LocalCharacterStore CharacterStore { get; set; }
        /// <summary>Configured <c>MagAllowedFactions</c>; null allows every faction.</summary>
        public int[] AllowedFactions { get; set; }
        /// <summary>Staff log line when the last message refused a character for its faction; null otherwise.</summary>
        public string CharacterCreateRefusal { get; private set; }
        public string StorageStatus { get; private set; } = "inactive";
        public string AuthenticatedAccount { get; private set; }
        /// <summary>Portal tickets in required mode; null keeps the development identity policy.</summary>
        public MagPortalTicketPolicy PortalTickets { get; set; }
        /// <summary>Portal account ID of a ticket-authenticated session; 0 otherwise.</summary>
        public uint PortalAccountId { get; private set; }
        public string PortalTicketStatus { get; private set; } = "inactive";
        /// <summary>Staff log line when the last message refused a portal ticket; null otherwise.</summary>
        public string PortalTicketRefusal { get; private set; }
        private readonly MagPortalTicketAssembly _portalTicket = new MagPortalTicketAssembly();
        /// <summary>Idle limit for portal account liveness; MAS.cs sets the application's client timeout.</summary>
        public int PortalLiveTimeoutSeconds { get; set; } = 30;
        private bool _portalSessionEnded;
        public bool IsPortalSessionLive(DateTime now) =>
            !_portalSessionEnded && !IsExpired(now, PortalLiveTimeoutSeconds);
        /// <summary>The connection closed: free its portal account for the next sign-in.</summary>
        public void EndPortalSession()
        {
            _portalSessionEnded = true;
            PortalTickets?.Sessions.Release(this);
        }
        // Portal tickets replace the development identity check, not the local account stack behind it.
        private bool AccountAuthEnabled => DevelopmentAuthEnabled || PortalTickets != null;
        private uint _selectedCharacterId;
        private DateTime _lastActivityUtc;

        public void ObserveActivity(DateTime now)
        {
            if (IsEstablished) _lastActivityUtc = now;
        }

        public bool IsExpired(DateTime now, int timeoutSeconds) =>
            IsEstablished && (now - _lastActivityUtc).TotalSeconds > timeoutSeconds;

        public IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> HandleMany(bool enabled, int applicationId,
            RT_MSG_CLIENT_APP_TO_PLUGIN envelope, DateTime now)
        {
            PortalTicketRefusal = null;
            CharacterCreateRefusal = null;
            if (!enabled || !MagPluginRouting.IsSelectedApplication(applicationId) || !envelope.IsValid ||
                !MagPluginRouting.IsClientPluginId(applicationId, envelope.PluginId))
                return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
            if (!MagPluginRouting.TryParseClient(envelope.Payload, applicationId, WireProtocolVersion, out var message))
            {
                ObserveActivity(now);
                return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
            }
            switch (message)
            {
                case MagKeepAlive _ when applicationId == 20231 && IsEstablished:
                    // The retail client keeps MAS open on character select (after a delete, for one) and sends a
                    // keepalive every 10 s; it closes the channel about 10 s after one goes unanswered. Echo it in
                    // every phase after the hello, as MAPS and MLS do, without changing the phase.
                    ObserveActivity(now);
                    return Reply(applicationId, new MagKeepAlive());
                case MagHello _ when State == SessionState.AwaitingHello:
                    State = SessionState.ProtocolInfoSent;
                    ObserveActivity(now);
                    return Reply(applicationId, new MagProtocolInfo { ProtocolVersion = WireProtocolVersion, BuildNumber = 0 });
                case MagProtocolInfo protocol when State == SessionState.ProtocolInfoSent && protocol.ProtocolVersion == WireProtocolVersion:
                    // Client build differences are nonfatal. Do not ping-pong the acknowledgement.
                    State = SessionState.ProtocolAcknowledged;
                    break;
                case MagNpAuthenticateRequest request when PortalTickets != null && State == SessionState.ProtocolAcknowledged:
                    {
                        var outcome = PortalTickets.Authenticate(_portalTicket, request, this, now);
                        PortalTicketStatus = outcome.Reason.Code();
                        PortalTicketRefusal = outcome.RefusalLog();
                        ObserveActivity(now);
                        if (!outcome.Accepted)
                        {
                            var refusal = MagPortalTicketPolicy.RefusalReply(request, outcome);
                            return refusal == null ? Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>() : Reply(applicationId, refusal);
                        }
                        AuthenticatedAccount = outcome.Account; PortalAccountId = outcome.AccountId;
                        State = SessionState.LocalDevelopmentAuthenticated;
                        return Reply(applicationId, request is MagRetailNpAuthenticateRequest
                            ? new MagRetailNpAuthenticateResponse { TransactionId = request.TransactionId, Success = true }
                            : new MagNpAuthenticateResponse { TransactionId = request.TransactionId, Success = true });
                    }
                case MagNpAuthenticateRequest request when PortalTickets == null && DevelopmentAuthEnabled &&
                    State == SessionState.ProtocolAcknowledged && MagDevelopmentAccountPolicy.Accepts(request):
                    AuthenticatedAccount = MagDevelopmentAccountPolicy.Account(request);
                    State = SessionState.LocalDevelopmentAuthenticated;
                    ObserveActivity(now);
                    return Reply(applicationId, request is MagRetailNpAuthenticateRequest
                        ? new MagRetailNpAuthenticateResponse { TransactionId = request.TransactionId, Success = true }
                        : new MagNpAuthenticateResponse { TransactionId = request.TransactionId, Success = true });
                case MagAccountLoginRequest request when AccountLoginEnabled && AccountAuthEnabled && CharacterStorageEnabled &&
                    (State == SessionState.LocalDevelopmentAuthenticated || State == SessionState.CharacterCreated):
                    MagLoginTicket ticket = null;
                    try
                    {
                        // Trailer scalars are uninitialized in this prototype. Preserve them in the model, but do not use them as credentials.
                        if (request.VersionMajor == 3 && request.VersionMinor == 3 && request.VersionBuild == 1 &&
                            request.DnasSignature == string.Empty && MagDevelopmentAccountPolicy.HasZeroRsa(request) && CharacterStore != null)
                        {
                            foreach (var character in CharacterStore.ReadForAccount(AuthenticatedAccount))
                                if (character.Name == request.AccountName) { ticket = LoginRegistry?.IssueForAccount(AuthenticatedAccount, character.Id, 1, now); if (ticket != null) _selectedCharacterId = character.Id; }
                        }
                        StorageStatus = ticket == null ? "account-login-denied" : "account-login-ticket-issued";
                    }
                    catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
                    { StorageStatus = "account-login-storage-error"; }
                    ObserveActivity(now);
                    if (ticket == null) return Reply(applicationId, request is MagRetailAccountLoginRequest
                        ? new MagRetailAccountLoginResponse { TransactionId = request.TransactionId, Result = 0 }
                        : new MagAccountLoginResponse { TransactionId = request.TransactionId, Result = 0 });
                    State = SessionState.AccountLoginSent;
                    return Reply(applicationId, ticket.CreateResponse(request.TransactionId));
                case MagCharacterDataRequest request when CharacterDataEnabled && AccountLoginEnabled && AccountAuthEnabled &&
                    CharacterStorageEnabled && State == SessionState.AccountLoginSent && MagDevelopmentAccountPolicy.HasZeroRsa(request):
                    try
                    {
                        if (CharacterStore != null)
                        {
                            foreach (var character in CharacterStore.ReadForAccount(AuthenticatedAccount))
                            {
                                bool selected = request.QueryKind == 1 ? request.AccountName == character.Name : request.AccountId == character.Id;
                                if (selected && character.Id == _selectedCharacterId)
                                {
                                    var dataReply = Reply(applicationId, new MagCharacterDataResponse { TransactionId = request.TransactionId, RequestId = request.RequestId,
                                        Success = true, Record = character.ToRecord() });
                                    State = SessionState.CharacterDataSent; StorageStatus = "local-character-data-served"; ObserveActivity(now);
                                    return dataReply;
                                }
                            }
                        }
                        StorageStatus = "character-data-identity-unavailable";
                    }
                    catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
                    { StorageStatus = "character-data-storage-error"; }
                    // A negative 0239 still requires a full record. Do not invent one for an unavailable identity.
                    break;
                case MagCreateCharacterRequest request when AccountAuthEnabled && CharacterStorageEnabled &&
                    (State == SessionState.LocalDevelopmentAuthenticated || State == SessionState.CharacterCreated):
                    var result = MagNetResult.Error;
                    if (!MagFactionAvailability.Allows(AllowedFactions, request.Faction))
                    {
                        // The hello mask hides unserved factions; a client that still asks gets a plain error.
                        StorageStatus = "faction-unavailable";
                        CharacterCreateRefusal = $"refused character creation for unserved faction {request.Faction} (allowed {MagFactionAvailability.Mask(AllowedFactions)})";
                        ObserveActivity(now);
                        return Reply(applicationId, new MagCreateCharacterResponse { TransactionId = request.TransactionId, Result = result });
                    }
                    try
                    {
                        if (CharacterStore == null) throw new IOException("Character store unavailable.");
                        var outcome = CharacterStore.CreateForAccount(request, AuthenticatedAccount); result = outcome.Result; StorageStatus = outcome.Reason;
                        if (result == MagNetResult.Success) State = SessionState.CharacterCreated;
                    }
                    catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
                    { StorageStatus = "storage-error-no-success"; }
                    ObserveActivity(now);
                    return Reply(applicationId, new MagCreateCharacterResponse { TransactionId = request.TransactionId, Result = result });
                case MagDeleteCharacterRequest request when AccountAuthEnabled && CharacterStorageEnabled &&
                    (State == SessionState.LocalDevelopmentAuthenticated || State == SessionState.CharacterCreated) &&
                    MagDevelopmentAccountPolicy.HasZeroRsa(request):
                    {
                        // The client opens MAS for this request, as for creation, but then stays on character select
                        // with the channel open: the session keeps its signed-in phase, so keepalives, another create,
                        // another delete and the account login all go on working. The store keeps the character (soft
                        // deletion); the client sees it leave the list either way.
                        bool deleted = false;
                        try
                        {
                            if (CharacterStore == null) throw new IOException("Character store unavailable.");
                            var outcome = CharacterStore.DeleteCharacterForAccount(AuthenticatedAccount, request.CharacterId, request.CharacterName);
                            deleted = outcome.Result == MagNetResult.Success; StorageStatus = outcome.Reason;
                        }
                        catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
                        { StorageStatus = "storage-error-no-success"; }
                        ObserveActivity(now);
                        return Reply(applicationId, new MagDeleteCharacterResponse { TransactionId = request.TransactionId, Success = deleted });
                    }
            }
            // Every unimplemented request remains observable only.
            ObserveActivity(now);
            return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>();
        }

        private IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> Reply(int applicationId, MagMessage message) =>
            new[] { MagPluginRouting.ToClient(message, applicationId, WireProtocolVersion) };
    }
}
