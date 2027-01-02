using System;
using System.Diagnostics;
using DotNetty.Common.Internal.Logging;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Text;
using System.Threading;
using System.Threading.Channels;
using System.Threading.Tasks;
using RT.Common;
using RT.Models;
using RT.Models.MAG;
using DmeClient = Server.Dme.Models.ClientObject;
using DmeProgram = Server.Dme.Program;
using DmeWorld = Server.Dme.Models.World;
namespace Server.Medius
{
    /// <summary>One shared local Horizon world; each member has a Rust-acknowledged reservation.</summary>
    public sealed partial class LocalDmeHost : Server.Dme.ILocalGameplaySink, IAsyncDisposable
    {
        sealed class Reservation
        {
            public string Id; public uint AccountId; public string Account; public uint CharacterId; public Action<MagCharacterRecord> Notify; public uint WireProtocol; public DmeClient Client; public DateTime Deadline; public byte Faction; public bool Accepted; public bool Claimed; public bool Invalidated; public string ReleaseReason; public string TerminalMatchId; public bool FragoActionBonusEnabled; public bool FragoObjectiveBonusEnabled; public bool ExtendedObjectiveRewardsEnabled; public bool RepairRewardsEnabled; public bool AssistRewardsEnabled; public bool AssistFragoBonusEnabled;
            public MagMlsSession QueueSession;
            public MagJoinGameRequest QueueRequest;
            // This human's DME UDP port, held until its transport has stopped.
            public MagDmePortBudget.Lease PortLease;
            // When the worker acknowledged this reservation's release, or the host gave up on it.
            public DateTime? ReleaseSettled;
        }
        sealed class PendingRelease { public Reservation Reservation; public string RequestId; public DateTime NextAttempt; public DateTime? FirstRejected; public bool InFlight; }
        static readonly IInternalLogger Logger = InternalLoggerFactory.GetInstance<LocalDmeHost>();
        readonly int _applicationId;
        readonly int _minimumPlayers;
        readonly MagMatchStartupPolicy _startupPolicy;
        readonly int _gameType;
        readonly int _maximumPlayers;
        readonly HashSet<byte> _allowedFactions;
        readonly LocalDmeHostOptions _options;
        readonly GameplayBridge _bridge;
        /// <summary>Reserve retries and deadline; see <see cref="GameplayAdmissionPolicy"/>.</summary>
        public GameplayAdmissionPolicy AdmissionPolicy { get; init; } = GameplayAdmissionPolicy.FromEnvironment();
        readonly LocalCharacterStore _store;
        readonly MagDmePortBudget _portBudget;
        readonly object _gate = new object();
        readonly SemaphoreSlim _admission = new SemaphoreSlim(1, 1);
        readonly Dictionary<string, Reservation> _reservations = new Dictionary<string, Reservation>(StringComparer.Ordinal);
        readonly Dictionary<string, PendingRelease> _pendingReleases = new Dictionary<string, PendingRelease>(StringComparer.Ordinal);
        readonly HashSet<string> _notifiedRewards = new HashSet<string>(StringComparer.Ordinal);
        readonly SemaphoreSlim _rewardSettlement;
        readonly SemaphoreSlim _rewardAcknowledgements = new SemaphoreSlim(1, 1);
        readonly SemaphoreSlim _loadoutSelectionSettlement = new SemaphoreSlim(1, 1);
        readonly GameplayLoadoutSelectionSettlement _loadoutSelections;
        readonly GameplayLoadoutRefreshQueue _loadoutRefreshes;
        readonly CancellationTokenSource _loadoutRefreshCancellation = new CancellationTokenSource();
        Task _loadoutRefreshWorker = Task.CompletedTask;
        bool _selectionRetry;
        DateTime _nextSelectionPoll;
        bool _rewardRetry;
        DateTime _nextRewardPoll;
        static Channel<(Reservation reservation, object message)> CreateEventQueue() =>
            Channel.CreateBounded<(Reservation, object)>(new BoundedChannelOptions(128) { SingleReader = true, FullMode = BoundedChannelFullMode.Wait });
        readonly Channel<(Reservation reservation, object message)> _events = CreateEventQueue();
        readonly Channel<(Reservation reservation, object message)> _resultsEvents = CreateEventQueue();
        readonly Task _worker;
        readonly Task _resultsEventWorker;
        readonly CancellationTokenSource _worldStreamCancellation = new CancellationTokenSource();
        readonly TaskCompletionSource<bool> _firstWorldStream = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        Task _worldStreamWorker = Task.CompletedTask;
        bool _worldStreamHealthy;
        // Legacy matches only: the connected gameplay worker accepted this host's
        // configure_match. A worker that restarts alone loses it (see ConfigureGameplayAsync).
        bool _gameplayConfigured;
        CancellationTokenSource _worldSubscription;
        // world_stream_resume_v1: the last frame routed from the worker's numbered
        // stream. While _worldStreamResuming, a broken stream keeps its reservations
        // and resubscribes after that frame until the grace period ends.
        bool _supportsWorldStreamResume;
        bool _supportsEventReplay;
        // control_plane_rebind_v1: this host's name on every subscribe_world. A worker that
        // outlived another Horizon process releases what that process admitted, instead of
        // refusing this world ID or sending frames that name the old one.
        readonly string _controlPlane = Id();
        bool _supportsControlPlaneRebind;
        // worker_drain_v1: the connected worker said it is shutting down; it admits no one. A process
        // never ends its own drain, so only another one's subscription acknowledgement clears this.
        bool _supportsWorkerDrain;
        bool _workerDraining;
        GameplayWorldStreamPosition _worldStreamPosition;
        bool _worldStreamResuming;
        // One interruption lasts from its first break until a stream has proved healthy, however many
        // resumes break again in between: the grace period runs from that first break.
        long _worldStreamGapStarted;
        int _worldStreamBreaks; // In the current interruption; 0 when there is none.
        long _worldStreamAcknowledged;
        TimeSpan _worldStreamResumeGrace = WorldStreamResumeGrace;
        TimeSpan _worldStreamProvenAfter = WorldStreamProvenAfter;
        /// <summary>Longest world-stream interruption that keeps players while it resumes.</summary>
        public static readonly TimeSpan WorldStreamResumeGrace = TimeSpan.FromSeconds(20);
        /// <summary>A stream is healthy again with the first frame this host handles this long after its acknowledgement.</summary>
        /// <remarks>The acknowledgement and replayed frames need no world step, and an early heartbeat can come
        /// from a step that had nothing to do yet. The worker closes the stream at the first step that fails
        /// and otherwise sends a frame at least once a second, so a frame this late normally means that the
        /// world has run since the acknowledgement. It is no proof when this host itself falls that far behind,
        /// for example while it stores receipts: the acknowledgement does not say where the replay ends, so a
        /// replayed frame handled late counts too, and a break after it starts a new grace period.</remarks>
        public static readonly TimeSpan WorldStreamProvenAfter = TimeSpan.FromSeconds(5);
        /// <summary>Attempts for one client event when the worker can replay its reply.</summary>
        public const int EventAttempts = 3;
        static readonly TimeSpan EventRetryDelay = TimeSpan.FromMilliseconds(250);
        // What an admission sends depends on these. Replaced as a whole under _gate when another worker
        // process may answer; an admission copies them once, under _gate, and uses only its copy.
        AdmissionCapabilities _admissionCapabilities;
        bool VerifyWorkerCapabilities => !InRegistry && _options.GameplayProtocol == 1793;
        IReadOnlyList<string> _workerCapabilityNames = Array.Empty<string>();
        readonly record struct AdmissionCapabilities(bool LoadoutLayoutChanges, bool FragoKillBonus, bool FragoActionBonus,
            bool FragoObjectiveBonus, bool ExtendedObjectiveRewards, bool RepairRewards, bool AssistRewards);
        bool _ready; bool _started; bool _disposed;
        bool _ownsIntegratedDme;
        // Started by MagLocalGameplayWorlds on a DME it owns (StartSharedAsync); ticked like a registry world.
        bool _sharedDme;
        public DmeWorld World { get; private set; }
        public MagDmePortBudget PortBudget => _portBudget;
        public bool IsReady { get { lock (_gate) return ReadyForAdmission; } }
        // Rust evicts a reservation that has sent no event for its 120 s idle timeout.
        // Horizon stops forwarding events once it releases, so after this grace a
        // definitively rejected release cannot still name a live Rust reservation.
        public static readonly TimeSpan RejectedReleaseRetryInterval = TimeSpan.FromSeconds(15);
        public static readonly TimeSpan RejectedReleaseAbandonAfter = TimeSpan.FromSeconds(150);
        /// <summary>Next attempt for a definitively rejected release, or null once it must be abandoned.</summary>
        public static DateTime? NextRejectedReleaseAttempt(DateTime firstRejectedUtc, DateTime nowUtc) =>
            nowUtc - firstRejectedUtc >= RejectedReleaseAbandonAfter ? null : nowUtc + RejectedReleaseRetryInterval;
        /// <summary>Release reason for a join whose gameplay reserve was not accepted, or accepted while Horizon was not ready.</summary>
        public static string AdmissionFailureReason(GameplayBridgeResponse reply, bool ready)
        {
            if (reply == null) return "admission_unanswered";
            if (reply.Ok != true) return reply.IsTransientFailure ? "admission_unavailable" : "admission_rejected";
            return ready ? "admission_accepted" : "admission_not_ready";
        }
        /// <summary>First reason a join request's own fields are unsupported here, or null.</summary>
        public static string JoinRequestRejection(MagJoinGameRequest request, bool retailApplication, Func<uint, bool> modeIsCurrent, bool authorizedParty = false)
        {
            if ((request is MagRetailJoinGameRequest) != retailApplication) return "request_application_mismatch";
            if (request is MagRetailJoinGameRequest retail && retail.PartyId != 0 && !authorizedParty) return "party_join_unsupported";
            if (request.Preference != 1) return "preference_unsupported";
            if (!modeIsCurrent(request.Value)) return "mode_not_current";
            if (request.ClientType != 0) return "client_type_unsupported";
            return null;
        }
        public static string JoinSessionRejection(MagMlsSession session)
        {
            if (session == null) return "session_application_mismatch";
            if (session.State != MagMlsSession.SessionState.Ready) return "session_not_ready";
            if (session.IsExpired(DateTime.UtcNow)) return "session_expired";
            if (session.AccountId == 0 || session.CharacterId == 0) return "session_without_character";
            if (!MagDevelopmentAccountPolicy.ValidAccount(session.AuthenticatedAccount)) return "account_not_allowed";
            return null;
        }
        /// <summary>What a 2.12 player is told for a named rejection: the queue is disabled when no world serves
        /// the mode or its world is down, else the generic refusal (a request or session this server cannot place).</summary>
        public static MagJoinResult212 Result212For(string rejection) =>
            rejection is "mode_not_current" or "host_not_ready" or "faction_matchmaking_disabled"
                ? MagJoinResult212.QueueDisabled : MagJoinResult212.Failed;
        string HostJoinSessionRejection(MagMlsSession session) =>
            session?.ApplicationId != _applicationId ? "session_application_mismatch" :
            JoinSessionRejection(session) ?? (IsReady ? null : "host_not_ready");
        static void LogJoinRejection(string reason, MagJoinGameRequest request) =>
            Logger.Warn($"Gameplay join rejected: reason={reason} preference={request.Preference} value={request.Value} client_type={request.ClientType} party={(request as MagRetailJoinGameRequest)?.PartyId.ToString() ?? "none"}");
        public static int SupportedMaximumPlayers(int applicationId, int gameType, bool hasDominationProfiles = false)
        {
            bool retail = applicationId == 20231;
            if (gameType != 2 && gameType != 3 && !(retail && (gameType == 0 || gameType == 1 || gameType == MagMatchProfile.EscalationGameType || gameType == MagMatchProfile.InterdictionGameType)))
                throw new ArgumentException("Local gameplay serves types2/3, plus retail Sabotage0, bounded Acquisition1, Escalation4 and Interdiction5.");
            return retail && (gameType == 0 || gameType == 1 || gameType == 3 || gameType == MagMatchProfile.EscalationGameType || gameType == MagMatchProfile.InterdictionGameType ||
                (gameType == 2 && hasDominationProfiles)) ? 64 : 8;
        }
        public LocalDmeHost(GameplayBridge bridge, LocalCharacterStore store, MagDmePortBudget portBudget = null) :
            this(bridge, store, LocalDmeHostOptions.FromLegacySettings(), portBudget: portBudget) { }

        /// <param name="portBudget">DME humans shared by every world of this process; null is unbounded.</param>
        public LocalDmeHost(GameplayBridge bridge, LocalCharacterStore store, LocalDmeHostOptions options,
            TimeProvider timeProvider = null, SemaphoreSlim progressionGate = null, MagDmePortBudget portBudget = null)
        {
            _options = options ?? throw new ArgumentNullException(nameof(options));
            _portBudget = portBudget ?? MagDmePortBudget.Unbounded();
            _timeProvider = timeProvider ?? TimeProvider.System;
            _applicationId = options.ApplicationId;
            _startupPolicy = options.StartupPolicy;
            _minimumPlayers = _startupPolicy.MinimumPlayers;
            _gameType = options.GameType;
            // Escalation and Interdiction use internal rows that exist only for 2.12 sessions.
            if ((_gameType == MagMatchProfile.EscalationGameType || _gameType == MagMatchProfile.InterdictionGameType) && options.GameplayProtocol != 1793)
                throw new ArgumentException("Escalation and Interdiction worlds (game types 4/5) serve only 2.12 clients (protocol 1793).", nameof(options));
            _maximumPlayers = _startupPolicy.MaximumPlayers;
            _allowedFactions = options.AllowedFactions.Select(faction => (byte)faction).ToHashSet();
            _bridge = bridge ?? throw new ArgumentNullException(nameof(bridge));
            _store = store ?? throw new ArgumentNullException(nameof(store));
            _rewardSettlement = progressionGate ?? new SemaphoreSlim(1, 1);
            _loadoutSelections = new GameplayLoadoutSelectionSettlement(_gate);
            _loadoutRefreshes = new GameplayLoadoutRefreshQueue(_gate, (target, revision, reason) =>
                Logger.Warn($"Active Armory refresh dropped: player={target.PlayerId} revision={revision} reason={reason}"));
            _worker = RunEvents(_events.Reader, false);
            _resultsEventWorker = RunEvents(_resultsEvents.Reader, true);
        }
        static string Id() => Guid.NewGuid().ToString("N");
        void BeginStart()
        {
            lock (_gate)
            {
                if (_started || _disposed) throw new InvalidOperationException("DME host is started or disposed.");
                _started = true;
            }
        }
        async Task StartWorldStreamAsync()
        {
            _worldStreamWorker = RunWorldStreamAsync();
            await _firstWorldStream.Task.WaitAsync(TimeSpan.FromSeconds(5));
        }
        public async Task StartAsync()
        {
            if (InRegistry) throw new InvalidOperationException("Use registry startup for a configured gameplay worker.");
            BeginStart();
            try
            {
                await HelloAndConfigureAsync();
                DmeProgram.SERVER_IP = _options.AdvertisedAddress;
                DmeProgram.RetailGameplayProtocol = _options.GameplayProtocol ?? 1740;
                DmeProgram.Settings.TCPPort = 10073;
                _portBudget.ApplyTo(DmeProgram.Settings);
                Logger.Info($"DME UDP port capacity: {_portBudget.Describe()}");
                DmeProgram.Plugins = Program.Plugins ?? new Server.Plugins.PluginsManager("plugins/");
                var manager = new Server.Dme.MediusManager(_applicationId) { LocalOnly = true };
                DmeProgram.Managers.Add(_applicationId, manager);
                _ownsIntegratedDme = true;
                CreateWorld(manager);
                DmeProgram.LocalGameplay = this;
                await StartWorldStreamAsync();
                await DmeProgram.TcpServer.StartAsync(); lock (_gate) _ready = true;
            }
            catch { await DisposeAsync(); throw; }
        }
        async Task HelloAndConfigureAsync()
        {
            var hello = await _bridge.RequestHelloAsync(new { v = 2, request_id = Id(), op = "hello" });
            InitializeGameplayHello(hello);
            bool hasDominationProfiles = UsesFactionMatchmaking && _matchProfiles.Any(profile => profile.GameType == 2);
            if (_maximumPlayers > SupportedMaximumPlayers(_applicationId, _gameType, hasDominationProfiles))
                throw new IOException("Expanded retail Domination admission requires all ordered faction profiles.");
            if (!UsesFactionMatchmaking && !await ConfigureGameplayAsync("startup"))
                throw new IOException("Gameplay match configuration was not acknowledged.");
        }
        /// <summary>Start this world on a local DME another owner runs (<see cref="MagLocalGameplayWorlds"/>):
        /// the same worker handshake and configuration as <see cref="StartAsync"/>, a world on
        /// <paramref name="manager"/>, and no DME globals, listener or transport of its own. The owner
        /// ticks it with <see cref="TickWorldAsync"/> and <see cref="FlushWorldOutput"/>.</summary>
        public async Task StartSharedAsync(Server.Dme.MediusManager manager)
        {
            if (InRegistry) throw new InvalidOperationException("Use registry startup for a configured gameplay worker.");
            if (manager?.LocalOnly != true || manager.ApplicationId != _applicationId)
                throw new ArgumentException("A shared local world requires the local DME manager for its application.", nameof(manager));
            BeginStart();
            try
            {
                lock (_gate) _sharedDme = true;
                await HelloAndConfigureAsync();
                CreateWorld(manager);
                await StartWorldStreamAsync();
                lock (_gate) _ready = true;
            }
            catch (TimeoutException error)
            {
                await DisposeAsync();
                throw new IOException("Shared local gameplay did not establish its world stream.", error);
            }
            catch { await DisposeAsync(); throw; }
        }
        /// <summary>Send the legacy match limits to the connected gameplay worker.</summary>
        /// <remarks>Gameplay starts every process in a one-player development default
        /// and only configure_match sets the real limits. A worker restarted on its
        /// own (for example a rolled Deployment) must be configured again before its
        /// world stream may open admission, or it would refuse every second player
        /// and stop respawning a long-lived player. Gameplay confirms identical
        /// limits on a live match and refuses different ones with
        /// match_configuration_locked; any refusal keeps admission closed and the
        /// world stream retries on its normal one-second cadence.</remarks>
        async Task<bool> ConfigureGameplayAsync(string reason)
        {
            var reply = await _bridge.RequestControlAsync(_startupPolicy.ConfigureRequest(Id(), _applicationId, _options.GameplayProtocol));
            if (reply?.Ok != true)
            {
                Logger.Warn($"Gameplay worker configuration refused: reason={reason} max={_maximumPlayers} min={_minimumPlayers} error={reply?.Error ?? "none"} failure={reply?.Failure.ToString() ?? "Unavailable"}; admission stays closed");
                return false;
            }
            lock (_gate) _gameplayConfigured = true;
            Logger.Info($"Configured gameplay worker: max={_maximumPlayers} min={_minimumPlayers} application={_applicationId}{(_options.GameplayProtocol is uint protocol ? $" protocol={protocol}" : "")} reason={reason}");
            return true;
        }
        /// <summary>A single world's worker refused admission as unconfigured: it is another process than
        /// the one behind the still-open world stream. Close admission and reconnect the stream, which
        /// releases the lost worker's players. The next worker is configured before the stream can become
        /// healthy again, or by the next formation.</summary>
        void GameplayConfigurationLost()
        {
            if (UsesFactionMatchmaking && InRegistry) return;
            CancellationTokenSource subscription;
            lock (_gate)
            {
                _gameplayConfigured = false;
                _worldStreamHealthy = false;
                // A restarted worker cannot replay this stream.
                _worldStreamPosition = null;
                subscription = _worldSubscription;
            }
            Logger.Warn("Gameplay worker reports match_not_configured; closing admission and reconnecting its world stream to reconfigure");
            try { subscription?.Cancel(); }
            catch (ObjectDisposedException) { } // That subscription already ended; the loop reconfigures.
        }
        void InitializeGameplayHello(GameplayBridgeResponse hello)
        {
            _supportsPartyReservations = hello?.SupportsPartyReservations == true;
            _supportsPartyLateEntry = hello?.SupportsPartyLateEntry == true;
            RequireLoadoutSelectionCapability(hello);
            InitializeFactionMatchmaking(hello);
            CheckDevelopmentProfilePin();
            _independentMatchCohorts = hello.Capabilities.Contains("independent_match_cohorts_v1", StringComparer.Ordinal);
            ReadWorkerCapabilities(hello);
            WorkerContract = MagWorkerContract.From(hello);
        }
        /// <summary>What the connected worker process can do. Unlike the match profiles and cohorts this
        /// world was started with, these belong to the process and are read again for the next one.</summary>
        void ReadWorkerCapabilities(GameplayBridgeResponse hello)
        {
            _workerCapabilityNames = hello.Capabilities;
            bool Lists(string capability) => hello.Capabilities.Contains(capability, StringComparer.Ordinal);
            _admissionCapabilities = new AdmissionCapabilities(hello.SupportsLoadoutLayoutChanges, Lists("frago_kill_bonus_v1"),
                Lists("frago_action_bonus_v1"), Lists("frago_objective_bonus_v1"), Lists("extended_objective_rewards_v1"),
                Lists("repair_rewards_v1"), Lists("assist_rewards_v1"));
            _supportsWorldStreamResume = hello.SupportsWorldStreamResume;
            _supportsEventReplay = hello.SupportsEventReplay;
            _supportsVoiceGroups = hello.SupportsVoiceGroups;
            _supportsControlPlaneRebind = hello.SupportsControlPlaneRebind;
            _supportsWorkerDrain = hello.SupportsWorkerDrain;
            _supportsAdminKill = hello.SupportsAdminKill;
        }
        sealed class WorkerCapabilityReadException(string reason) : IOException(reason);

        async Task<bool> RefreshWorkerCapabilitiesAsync(CancellationToken cancellation, bool confirm = false)
        {
            var deadline = VerifyWorkerCapabilities ? GameplayBridge.ReconnectHelloDeadline : GameplayBridge.RequestDeadline;
            var hello = await _bridge.RequestHelloAsync(new { v = 2, request_id = Id(), op = "hello" }, deadline, cancellation);
            cancellation.ThrowIfCancellationRequested();
            if (hello?.Ok != true)
            {
                if (!VerifyWorkerCapabilities) return false;
                var failure = hello?.Failure ?? GameplayBridgeFailure.Unavailable;
                throw new WorkerCapabilityReadException(failure == GameplayBridgeFailure.None
                    ? $"refused error={GameplayBridge.DescribeRefusal(hello.Error)}" : failure.ToString());
            }
            if (VerifyWorkerCapabilities && !HasLoadoutSelectionCapability(hello))
                throw new WorkerCapabilityReadException("missing_required_capabilities");
            if (confirm)
            {
                if (!_workerCapabilityNames.ToHashSet(StringComparer.Ordinal).SetEquals(hello.Capabilities))
                    throw new WorkerCapabilityReadException("changed_during_subscription");
            }
            else lock (_gate) ReadWorkerCapabilities(hello);
            return true;
        }

        void LogWorkerCapabilityChanges(IReadOnlyList<string> previous)
        {
            var added = _workerCapabilityNames.Except(previous, StringComparer.Ordinal).Order(StringComparer.Ordinal).ToArray();
            var removed = previous.Except(_workerCapabilityNames, StringComparer.Ordinal).Order(StringComparer.Ordinal).ToArray();
            if (added.Length != 0 || removed.Length != 0)
                Logger.Info($"Gameplay worker capabilities changed: {StreamScope} added=[{string.Join(",", added)}] removed=[{string.Join(",", removed)}]");
        }
        static bool HasLoadoutSelectionCapability(GameplayBridgeResponse hello) =>
            hello?.Ok == true && hello.SupportsCommittedLoadoutSelections && hello.SupportsActiveLoadoutRefresh;
        public static void RequireLoadoutSelectionCapability(GameplayBridgeResponse hello)
        {
            if (!HasLoadoutSelectionCapability(hello))
                throw new IOException("Gameplay service lacks committed_loadout_selection_v1 or active_loadout_refresh_v1; admission remains disabled.");
        }
        public MagServerStatusResponse Status(int transactionId)
        {
            lock (_gate)
            {
                // An Escalation world's arrays carry its internal game type's row after the v1.0 rows.
                int slots = Mag212LobbyTranslation.LobbySlots(_gameType);
                var status = new MagServerStatusResponse
                {
                    TransactionId = transactionId, ContractOwners = Enumerable.Repeat((byte)255, 9).ToArray(),
                    MinimumPlayers = Enumerable.Repeat((uint)_minimumPlayers, slots / 3).ToArray(), QueueEnabled = new bool[slots],
                    PlayersInGame = new uint[slots], QueueSizes = new uint[slots]
                };
                if (!UsesFactionMatchmaking && ReadyForAdmission)
                    foreach (var faction in _allowedFactions) status.QueueEnabled[_gameType * 3 + faction] = true;
                var now = DateTime.UtcNow;
                foreach (var reservation in _reservations.Values)
                {
                    var client = reservation.Client;
                    if (!IsLiveCohort(reservation) || !reservation.Accepted || reservation.Invalidated || reservation.TerminalMatchId != null || reservation.Deadline <= now || reservation.Faction > 2 ||
                        client == null || client.IsDestroyed || client.Disconnected || World == null ||
                        !client.DmeWorld.Clients.TryGetValue(client.DmeId, out var member) || member != client ||
                        (client.Tcp != null && !client.Tcp.Active)) continue;
                    // Native status matrices are game type first, then faction.
                    // These are authenticated world members, not physical spawns.
                    int index = (UsesFactionMatchmaking?_formedProfile.GameType:_gameType) * 3 + reservation.Faction;
                    if (reservation.Claimed && client.IsAuthenticated && client.Tcp?.Active == true) status.PlayersInGame[index]++;
                    else status.QueueSizes[index]++;
                }
                AddQueuedStatus(status);
                return status;
            }
        }
        public Task<MagJoinGameResponse> JoinAsync(MagMlsSession session, MagJoinGameRequest request, Action<MagCharacterRecord> notify = null) =>
            JoinAsync(session, request, notify, null, requeueOnFailure: false);

        /// <summary>Admission attempts left for one join. A reserve the worker never answered
        /// may be retried while any remain.</summary>
        sealed class AdmissionAttempts
        {
            public readonly int Total;
            public readonly bool CanRequeue;
            public int Used = 1;
            public AdmissionAttempts(int total, bool canRequeue) { Total = total; CanRequeue = canRequeue; }
            public bool TryTake() { if (Used >= Total) return false; Used++; return true; }
        }
        /// <summary>A join's reply, or the released reservation to retry after.</summary>
        sealed record JoinOutcome(MagJoinGameResponse Response, Reservation Retry = null)
        {
            public static implicit operator JoinOutcome(MagJoinGameResponse response) => new(response);
        }

        // ownerCurrent is checked under _gate. An old callback cannot allocate
        // or reserve after its exact forwarded queue entry was replaced.
        internal Task<MagJoinGameResponse> JoinAsync(MagMlsSession session, MagJoinGameRequest request,
            Action<MagCharacterRecord> notify, Func<bool> ownerCurrent) =>
            JoinAsync(session, request, notify, ownerCurrent, requeueOnFailure: true);

        // A direct multi-world join also needs an ownership fence, but has no
        // queue pump. Its unanswered reserve must still end with failure 2.
        internal async Task<MagJoinGameResponse> JoinAsync(MagMlsSession session, MagJoinGameRequest request,
            Action<MagCharacterRecord> notify, Func<bool> ownerCurrent, bool requeueOnFailure)
        {
            var response = await JoinWithRetriesAsync(session, request, notify, ownerCurrent, requeueOnFailure);
            MagMetrics.Shared.Admission(MetricsWorld, response.Result);
            return response;
        }
        async Task<MagJoinGameResponse> JoinWithRetriesAsync(MagMlsSession session, MagJoinGameRequest request,
            Action<MagCharacterRecord> notify, Func<bool> ownerCurrent, bool requeueOnFailure)
        {
            // A reserve the worker never answered is retried here, up to the
            // policy's attempts: an idle bridge's first exchange can be lost.
            var attempts = new AdmissionAttempts(AdmissionPolicy.Attempts, requeueOnFailure);
            while (true)
            {
                var outcome = await JoinOnceAsync(session, request, notify, ownerCurrent, attempts);
                if (outcome.Retry == null)
                {
                    // A queued join keeps its place when the worker, not the player, is why it failed: the world
                    // is closed, or its worker is another one now that was never told this join's formation.
                    bool workerLost; lock (_gate) workerLost = !ReadyForAdmission || (!InRegistry && _formationLost);
                    return workerLost && requeueOnFailure && outcome.Response.Result == 2
                        ? JoinResponse(request.TransactionId, 6, MagJoinResult212.QueueDisabled) : outcome.Response;
                }
                // The unanswered reservation must be released on the worker
                // before the same account can reserve again.
                if (!await SettleAdmissionReleaseAsync(outcome.Retry))
                {
                    Logger.Warn($"Gameplay admission retry abandoned: reason=release_unacknowledged attempts={attempts.Used}/{attempts.Total} queued={attempts.CanRequeue}");
                    return UnansweredAdmissionResponse(request.TransactionId, attempts.CanRequeue);
                }
            }
        }

        /// <summary>The reply once a worker has not answered any admission attempt.</summary>
        /// <remarks>A queued join (faction matchmaking or the configured registry) answers 6, which
        /// returns the ticket to its queue: the player keeps receiving waiting updates, can cancel,
        /// and is offered to a world again. The direct legacy join has no queue to return to and
        /// keeps the ordinary failure result 2. No reply that returns the retail client from its
        /// queue screen to the lobby has been recovered.</remarks>
        MagJoinGameResponse UnansweredAdmissionResponse(int transactionId, bool canRequeue)
        {
            MagMetrics.Shared.AdmissionUnanswered(MetricsWorld);
            return JoinResponse(transactionId, canRequeue ? (byte)6 : (byte)2, MagJoinResult212.QueueDisabled);
        }

        /// <summary>Wait, within the admission deadline, for the worker to acknowledge the
        /// release of an unanswered reservation. True once no release for it is pending.</summary>
        async Task<bool> SettleAdmissionReleaseAsync(Reservation reservation)
        {
            var until = DateTime.UtcNow + AdmissionPolicy.Deadline + AdmissionPolicy.Deadline + TimeSpan.FromSeconds(1);
            while (true)
            {
                PendingRelease pending;
                bool due;
                lock (_gate)
                {
                    if (_disposed) return false;
                    if (!_pendingReleases.TryGetValue(reservation.Id, out pending) || pending.Reservation != reservation) return true;
                    due = !pending.InFlight && pending.NextAttempt <= DateTime.UtcNow;
                }
                if (DateTime.UtcNow >= until) return false;
                if (due) await RetryReleaseAsync(pending);
                else await Task.Delay(TimeSpan.FromMilliseconds(50));
            }
        }

        async Task<GameplayBridgeResponse> RequestAdmissionAsync(object reserve, int player, AdmissionAttempts attempts,
            AdmissionCapabilities capabilities)
        {
            while (true)
            {
                var reply = await _bridge.RequestControlAsync(reserve, AdmissionPolicy.Deadline);
                // Only a reserve that never left Medius is sent again as it is: the
                // worker cannot have seen it. A sent one is released and retried.
                if (reply?.IsTransientFailure != true || !reply.RequestNotSent || !attempts.TryTake()) return reply;
                lock (_gate) if (VerifyWorkerCapabilities && (!ReadyForAdmission || capabilities != _admissionCapabilities)) return reply;
                Logger.Warn($"Gameplay admission not delivered: player={player} failure={reply.Failure} elapsed_ms={reply.ElapsedMilliseconds}; sending it again over a new connection (attempt {attempts.Used} of {attempts.Total})");
            }
        }

        async Task<JoinOutcome> JoinOnceAsync(MagMlsSession session, MagJoinGameRequest request,
            Action<MagCharacterRecord> notify, Func<bool> ownerCurrent, AdmissionAttempts attempts)
        {
            var failure = JoinResponse(request.TransactionId, 2);
            // Party membership/admission is not implemented. Do not silently turn a party request into a solo join.
            var rejection = JoinRequestRejection(request, _applicationId == 20231, RequestedModeIsCurrent) ?? HostJoinSessionRejection(session);
            if (rejection != null)
            {
                LogJoinRejection(rejection, request);
                // With faction matchmaking the mode was accepted when the join was queued: a mismatch here is a
                // formation that has just changed, not a mode without a world.
                failure.Result212 = rejection == "mode_not_current" && UsesFactionMatchmaking ? MagJoinResult212.Failed : Result212For(rejection);
                return InRegistry && rejection == "host_not_ready" ? JoinResponse(request.TransactionId, 6) : failure;
            }
            await _admission.WaitAsync();
            MagDmePortBudget.Lease lease = null;
            try
            {
                lock (_gate) if (ownerCurrent != null && !ownerCurrent()) return failure;
                await ReleasePriorResultsAsync(session.AuthenticatedAccount, session.CharacterId);
                PendingRelease pending;
                lock (_gate) pending = _pendingReleases.Values.FirstOrDefault(r => !IsResultsCohort(r.Reservation) && r.Reservation.Account == session.AuthenticatedAccount);
                if (pending != null) await RetryReleaseAsync(pending);
                Reservation reservation;
                DmeClient client;
                GameplayBridgeResponse admittedReply = null;
                bool admittedRouted = false;
                Task<GameplayBridgeResponse> acknowledgement = null;
                // A reward must either precede the snapshot read or reach the reserved actor by ACK.
                // Release and reply settlement below can themselves settle rewards and require this gate.
                await _rewardSettlement.WaitAsync();
                try
                {
                    DmeWorld admissionWorld;
                    AdmissionCapabilities capabilities;
                    lock (_gate)
                    {
                        if (ownerCurrent != null && !ownerCurrent()) return failure;
                        if (InRegistry && !ReadyForAdmission) return JoinResponse(request.TransactionId, 6);
                        if (_independentMatchCohorts)
                        {
                            if (_admissionTerminal && (UsesFactionMatchmaking || !AdvanceTerminalCohort())) return JoinResponse(request.TransactionId, 6);
                        }
                        else if (_reservations.Values.Any(r => r.TerminalMatchId != null)) return JoinResponse(request.TransactionId, 6);
                        if (_pendingReleases.Values.Any(p => !IsResultsCohort(p.Reservation) &&
                            (p.Reservation.TerminalMatchId != null || p.Reservation.Account == session.AuthenticatedAccount))) return JoinResponse(request.TransactionId, 6);
                        if (_reservations.Values.Any(r => IsLiveCohort(r) && r.AccountId == session.AccountId) || !HasRewardOwnerCapacity(1))
                            return JoinResponse(request.TransactionId, 6);
                        if (_reservations.Values.Count(IsLiveCohort) >= _maximumPlayers) return JoinResponse(request.TransactionId, 6, MagJoinResult212.Full);
                        // Every DME port is in use: the same "not now" answer as a
                        // full world, which keeps a queued player waiting.
                        lease = _portBudget.TryAcquire();
                        if (lease == null)
                        {
                            LogPortHold("Gameplay join held: reason=dme_port_capacity");
                            return JoinResponse(request.TransactionId, 6, MagJoinResult212.Full);
                        }
                        admissionWorld = AdmissionWorld;
                        capabilities = _admissionCapabilities;
                    }
                    StoredCharacter character;
                    try { character = _store.ReadForAccount(session.AuthenticatedAccount).SingleOrDefault(c => c.Id == session.CharacterId); }
                    catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException) { return failure; }
                    if (character == null) return failure;
                    if (UsesFactionMatchmaking ? !_formedProfile.Serves(character.Faction) : !_allowedFactions.Contains(character.Faction)) return JoinResponse(request.TransactionId, 4);
                    var record = character.ToRecord();
                    GameplayAdmissionLoadouts admissionLoadouts;
                    try { admissionLoadouts = GameplayLoadoutAdmission.Project(character, record, _store.LoadoutCatalog, capabilities.LoadoutLayoutChanges); }
                    catch (InvalidDataException) { return failure; }
                    var allocation = await admissionWorld.OnJoinGameRequest(new MediusServerJoinGameRequest { ConnectInfo = new NetConnectionInfo { SessionKey = session.SessionKey } });
                    if (allocation.Confirmation != MGCL_ERROR_CODE.MGCL_SUCCESS || !admissionWorld.Clients.TryGetValue(allocation.DmeClientIndex, out client)) return failure;
                    client.ApplicationId = _applicationId;
                    var prepared = PrepareReservation(session, ownerCurrent == null ? null : request, notify, character, record, admissionLoadouts, client, capabilities);
                    reservation = prepared.Owner;
                    var admissionCharacter = prepared.Character;
                    var reserve = new { v = 2, request_id = Id(), op = "reserve", reservation_id = reservation.Id,
                        world_id = (uint)World.WorldId, player_id = (ushort)client.DmeId, account_id = character.Id, session_key = client.SessionKey, access_key = client.Token,
                        character = admissionCharacter };
                    lock (_gate)
                    {
                        bool owned = ownerCurrent == null || ownerCurrent();
                        // A reserve for a lost formation could enter the match alone: the others would never follow.
                        // The stream can change while the character is being projected.
                        bool registered = (!VerifyWorkerCapabilities || (ReadyForAdmission && capabilities == _admissionCapabilities)) &&
                            (InRegistry ? ReadyForAdmission : !(UsesFactionMatchmaking && _formationLost)) &&
                            admissionWorld.Manager.GetClientByAccessToken(client.Token) == client &&
                            admissionWorld.Manager.GetClientBySessionKey(client.SessionKey) == client;
                        if (owned && registered)
                        {
                            _reservations.Add(reservation.Id, reservation);
                            _rewardOwners.Add(reservation.Id, reservation);
                            reservation.PortLease = lease;
                            lease = null;
                            acknowledgement = RequestAdmissionAsync(reserve, client.DmeId, attempts, capabilities);
                        }
                        else
                        {
                            admissionWorld.Manager.RemoveClient(client);
                            admissionWorld.RemoveLocalClient(client);
                        }
                    }
                    if (acknowledgement == null)
                    {
                        await client.Stop();
                        return InRegistry ? JoinResponse(request.TransactionId, 6) : failure;
                    }
                    if (!InRegistry)
                    {
                        admittedReply = await acknowledgement;
                        lock (_gate) admittedRouted = Route(admittedReply);
                    }
                }
                finally { _rewardSettlement.Release(); }
                if (InRegistry)
                {
                    // The pending owner can now capture concurrent durable
                    // writes. Other workers need not wait for this network ACK.
                    admittedReply = await acknowledgement;
                    lock (_gate) admittedRouted = Route(admittedReply);
                }
                await ObserveReceiptsAsync(admittedReply, admittedRouted);
                bool admitted = admittedReply?.Ok == true && (!InRegistry || admittedRouted);
                bool ready; bool readyFlag; bool streamHealthy; lock (_gate) { readyFlag = _ready; streamHealthy = HasWorldStreamLease; ready = ReadyForAdmission; }
                if (!admitted || !ready)
                {
                    // Gameplay may record the reservation before a later step of its reserve
                    // fails, so name the cause here instead of the default transport_closed.
                    reservation.ReleaseReason = AdmissionFailureReason(admittedReply, ready);
                    if (admittedReply?.Failure == GameplayBridgeFailure.None && admittedReply.Error == "match_not_configured")
                        GameplayConfigurationLost();
                    Logger.Warn($"Gameplay admission refused: player={client.DmeId} reason={reservation.ReleaseReason} error={admittedReply?.Error ?? "none"} failure={admittedReply?.Failure.ToString() ?? "Unavailable"} elapsed_ms={admittedReply?.ElapsedMilliseconds ?? -1} ready={readyFlag} world_stream={streamHealthy} attempt={attempts.Used}/{attempts.Total}");
                    // A worker forgets its formation when its last player leaves, for example after the release
                    // of a reserve it answered too late. The process is the same and its stream stays.
                    bool formationForgotten = UsesFactionMatchmaking && admittedReply?.Failure == GameplayBridgeFailure.None &&
                        admittedReply.Error == "match_profile_not_selected";
                    bool drainRefusal = admittedReply?.Failure == GameplayBridgeFailure.None && admittedReply.Error == "worker_draining";
                    bool terminalRefusal = _independentMatchCohorts && admittedReply?.Failure == GameplayBridgeFailure.None &&
                        admittedReply.Error is "results_cohort_limit" or "match_finished";
                    // The worker did not answer: it may or may not hold the reservation.
                    // Releasing it settles either case; then try again, or requeue.
                    bool unanswered = ready && (admittedReply == null || admittedReply.IsTransientFailure);
                    bool retry;
                    lock (_gate) retry = unanswered && (ownerCurrent == null || ownerCurrent()) && attempts.TryTake();
                    // These refusals precede any Rust reservation: nothing is left to release, and no reward can
                    // follow. A release retry would hold the next live admission against an unused ID.
                    await ReleaseReservationAsync(reservation, !terminalRefusal && !drainRefusal && !formationForgotten);
                    if (retry)
                    {
                        Logger.Warn($"Gameplay admission retrying: player={client.DmeId} attempt={attempts.Used}/{attempts.Total} after release of the unanswered reservation");
                        return new JoinOutcome(failure, reservation);
                    }
                    if (unanswered)
                    {
                        var unansweredReply = UnansweredAdmissionResponse(request.TransactionId, attempts.CanRequeue);
                        Logger.Warn($"Gameplay admission unanswered after {attempts.Used} attempt(s): player={client.DmeId} result={unansweredReply.Result} queued={attempts.CanRequeue}");
                        return unansweredReply;
                    }
                    // The worker started to shut down before its notice arrived, or needs a new formation; do not ask it again at once.
                    if (drainRefusal || formationForgotten) lock (_gate)
                    {
                        _nextFormationAttempt = DateTime.UtcNow.AddSeconds(1);
                        if (formationForgotten) _formationLost = true;
                    }
                    failure.Result212 = !ready || drainRefusal ? MagJoinResult212.QueueDisabled :
                        admittedReply?.Failure == GameplayBridgeFailure.None && admittedReply.Error == "match_full" ? MagJoinResult212.Full : MagJoinResult212.Failed;
                    return terminalRefusal || (InRegistry && !ready) || (attempts.CanRequeue && (!ready || drainRefusal || formationForgotten)) ? JoinResponse(request.TransactionId, 6) : failure;
                }
                lock (_gate)
                {
                    if (!Current(reservation) || reservation.Invalidated || !ReadyForAdmission ||
                        (ownerCurrent != null && !ownerCurrent()))
                    {
                        reservation.Invalidated = true;
                        reservation.ReleaseReason = HasWorldStreamLease ? "admission_closed" : "world_stream_gap";
                        if (!ReadyForAdmission) failure.Result212 = MagJoinResult212.QueueDisabled;
                        return InRegistry ? JoinResponse(request.TransactionId, 6) : failure;
                    }
                    if (!IsResultsCohort(reservation))
                    {
                        NoteMatchAdmission();
                        reservation.Accepted = true;
                    }
                }
                if (!reservation.Accepted)
                {
                    reservation.ReleaseReason = "admission_after_terminal";
                    await ReleaseAsync(reservation);
                    return JoinResponse(request.TransactionId, 6);
                }
                // Reconcile once after admission, closing saves committed between
                // the initial store read and registration/reserve acknowledgement.
                ArmoryLoadoutCommitted(reservation.Account, reservation.CharacterId);
                Logger.Info($"Gameplay admission accepted: {StreamScope} player={client.DmeId} dme_ports={_portBudget.InUse}/{_portBudget.Capacity?.ToString() ?? "unbounded"}");
                PublishAdmissionRecord(reservation);
                return PrepareJoinDescriptor(request.TransactionId, client);
            }
            finally
            {
                // Returned only after any allocated client has stopped above.
                lease?.Dispose();
                _admission.Release();
            }
        }
        /// <summary>A 2.12 client takes its in-match level, XP, skill points and leadership from the last
        /// 0x0267 character record it received, and its results screen compares that record with the one
        /// published after rewards. Each admitted 2.12 player is therefore sent its current record through
        /// its reservation's callback, which writes it in the session's own protocol. v1.0 sessions are
        /// sent nothing new here.</summary>
        void PublishAdmissionRecord(Reservation reservation)
        {
            if (reservation.WireProtocol != 1793 || reservation.Notify == null) return;
            StoredCharacter current;
            try { current = _store.ReadCharacter(reservation.Account, reservation.CharacterId); }
            catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
            { Logger.Warn($"Gameplay admission record not sent: character={reservation.CharacterId} error={e.GetType().Name}"); return; }
            if (current == null) { Logger.Warn($"Gameplay admission record not sent: character={reservation.CharacterId} reason=character_missing"); return; }
            try { reservation.Notify(current.ToRecord()); }
            catch (ArgumentException e) { Logger.Warn($"Gameplay admission record not sent: character={reservation.CharacterId} error={e.GetType().Name}"); }
        }

        (Reservation Owner, Dictionary<string, object> Character) PrepareReservation(
            MagMlsSession session, MagJoinGameRequest request, Action<MagCharacterRecord> notify,
            StoredCharacter character, MagCharacterRecord record, GameplayAdmissionLoadouts admissionLoadouts, DmeClient client,
            AdmissionCapabilities capabilities)
        {
        var progressionCatalog = _store.ProgressionCatalog;
        bool assistRewardsEnabled = capabilities.AssistRewards && _applicationId == 20231 && progressionCatalog?.AssistRewardsEnabled == true;
        string metricsWorld = MetricsWorld;
        client.RoundTripMeasured = elapsed => MagMetrics.Shared.RoundTrip(metricsWorld, elapsed);
        var reservation = new Reservation {
            Id = Id(), AccountId = character.Id, Account = session.AuthenticatedAccount, CharacterId = character.Id,
            Faction = character.Faction, Notify = notify, WireProtocol = session.WireProtocolVersion, Client = client, Deadline = DateTime.UtcNow.AddSeconds(30),
            QueueSession = request == null ? null : session,
            QueueRequest = request,
            FragoActionBonusEnabled = capabilities.FragoActionBonus && _applicationId == 20231 && progressionCatalog?.FragoActionBonusEnabled == true,
            FragoObjectiveBonusEnabled = capabilities.FragoObjectiveBonus && _applicationId == 20231 && progressionCatalog?.FragoBonusEnabled == true,
            ExtendedObjectiveRewardsEnabled = capabilities.ExtendedObjectiveRewards && _applicationId == 20231 &&
                progressionCatalog?.ExtendedObjectiveRewardsEnabled == true,
            RepairRewardsEnabled = capabilities.RepairRewards && _applicationId == 20231 && progressionCatalog?.RepairRewardsEnabled == true,
            AssistRewardsEnabled = assistRewardsEnabled,
            AssistFragoBonusEnabled = assistRewardsEnabled && capabilities.FragoKillBonus && progressionCatalog?.FragoBonusEnabled == true
        };
        var admissionCharacter = new Dictionary<string, object> {
            ["loadout_account_id"] = reservation.Account,
            ["leadership"] = character.Leadership == null ? null : new GameplayLeadershipRecord(character.Leadership),
            ["leadership_progression_enabled"] = progressionCatalog?.InitialLeadershipPoints.HasValue == true,
            ["account_id"] = progressionCatalog == null ? null : reservation.Account,
            ["progression"] = progressionCatalog == null ? null : new { experience = record.Experience, level = record.Level, skill_points = record.SkillPoints },
            ["skills"] = record.Skills, ["character_id"] = record.AccountId, ["name"] = StoredCharacter.DisplayNameFor(record.Name, record.NpId),
            ["faction"] = record.Faction, ["head"] = record.HeadId, ["voice"] = record.VoiceId,
            ["universe_id"] = record.UniverseId, ["loadouts"] = admissionLoadouts
        };
        // Older workers reject unknown character fields even when their value is false.
        if (capabilities.FragoKillBonus)
            admissionCharacter["frago_bonus_enabled"] = _applicationId == 20231 && progressionCatalog?.FragoBonusEnabled == true;
        if (capabilities.FragoActionBonus)
            admissionCharacter["frago_action_bonus_enabled"] = reservation.FragoActionBonusEnabled;
        if (capabilities.FragoObjectiveBonus)
            admissionCharacter["frago_objective_bonus_enabled"] = reservation.FragoObjectiveBonusEnabled;
        if (capabilities.ExtendedObjectiveRewards)
            admissionCharacter["extended_objective_rewards_enabled"] = reservation.ExtendedObjectiveRewardsEnabled;
        if (capabilities.RepairRewards)
            admissionCharacter["repair_rewards_enabled"] = reservation.RepairRewardsEnabled;
        if (capabilities.AssistRewards)
            admissionCharacter["assist_rewards_enabled"] = reservation.AssistRewardsEnabled;
            return (reservation, admissionCharacter);
        }

        MagJoinGameResponse PrepareJoinDescriptor(int transaction, DmeClient client)
        {
            var response = JoinResponse(transaction, 0);
            response.MediusWorldUid = (uint)World.WorldId;
            response.ConnectionType = 3;
            response.AddressType = 1;
            response.ServerAddress = FixedAscii(_options.AdvertisedAddress.ToString(), 16);
            response.ServerPort = _options.GameTcpPort;
            response.WorldId = (uint)World.WorldId;
            response.AccessKey = FixedAscii(client.Token, 17);
            return response;
        }

        /// <param name="result">The lobby's own result: 6 keeps a queued player waiting.</param>
        /// <param name="result212">What a 2.12 session is told if this answer refuses its join.</param>
        MagJoinGameResponse JoinResponse(int transactionId, byte result, MagJoinResult212? result212 = null)
        {
            MagJoinGameResponse response = _applicationId == 20231 ? new MagRetailJoinGameResponse() : new MagJoinGameResponse();
            response.TransactionId = transactionId; response.Result = result; response.Result212 = result212; return response;
        }
        static byte[] FixedAscii(string value, int length) { var b = new byte[length]; Encoding.ASCII.GetBytes(value).CopyTo(b, 0); return b; }
        internal bool HasClaimedAdmission(string account)
        {
            lock (_gate) return _reservations.Values.Any(r => IsLiveCohort(r) && r.Account == account && r.Claimed && !r.Invalidated);
        }
        Reservation Find(DmeClient client) => _reservations.Values.FirstOrDefault(r => r.Client == client);
        bool Current(Reservation r) => r != null && _reservations.TryGetValue(r.Id, out var current) && current == r;
        public bool TryBind(DmeClient client, RT_MSG_CLIENT_CONNECT_TCP_AUX_UDP connect)
        {
            lock (_gate)
            {
                var r = Find(client);
                if (!ReadyForGameplay || r == null || (InRegistry && !r.Accepted) || IsResultsCohort(r) || r.Invalidated || r.Claimed || r.Deadline <= DateTime.UtcNow || client == null || client.IsDestroyed ||
                    connect.AppId != _applicationId || connect.ARG1 != (uint)World.WorldId || connect.SessionKey != client.SessionKey || connect.AccessToken != client.Token) return false;
                r.Claimed = true; return true;
            }
        }
        public bool CanUse(DmeClient client) { lock (_gate) { var r = Find(client); return ReadyForGameplay && r != null && !r.Invalidated && r.Claimed && r.Deadline > DateTime.UtcNow; } }
        public void Connected(DmeClient client) { lock (_gate) if (CanUse(client)) Find(client).Deadline = DateTime.UtcNow.AddSeconds(120); }
        public void Event(DmeClient client, string transport, byte rtType, byte? pluginId, byte[] payload)
        {
            lock (_gate)
            {
                if (!CanUse(client) || !client.IsAuthenticated) return;
                var r = Find(client);
                if (payload == null || payload.Length > 16384 || (transport != "tcp" && transport != "udp")) { r.Invalidated = true; r.ReleaseReason = "invalid_event"; return; }
                var message = new { v = 2, request_id = Id(), op = "event", reservation_id = r.Id, world_id = (uint)World.WorldId, player_id = (ushort)client.DmeId,
                    transport, direction = "client_to_server", rt_type = rtType, plugin_id = pluginId, payload_hex = Convert.ToHexString(payload).ToLowerInvariant() };
                bool archived = IsArchivedTransport(r);
                var queue = archived ? _resultsEvents : _events;
                if (!queue.Writer.TryWrite((r, message)) && !archived) { r.Invalidated = true; r.ReleaseReason = "event_queue_full"; }
            }
        }
        /// <summary>End a client whose UDP moved to another port for good. The next world tick releases it
        /// exactly as after a disconnect. False outside a running match: before its transport is bound and
        /// connected, on the results screen, once its TCP connection is gone, or already being released.</summary>
        public bool EndMovedSession(DmeClient client)
        {
            lock (_gate)
            {
                if (!CanUse(client) || !client.IsAuthenticated || client.IsDestroyed || client.Disconnected || client.Tcp?.Active != true) return false;
                var r = Find(client);
                if (IsResultsCohort(r) || r.TerminalMatchId != null) return false;
                r.Invalidated = true; r.ReleaseReason = Server.Dme.UdpSourceDrops.EndedReason;
                return true;
            }
        }
        // Called with _gate held; validate the entire batch before queueing anything.
        bool Route(GameplayBridgeResponse reply)
        {
            if (reply?.Ok != true || (InRegistry && _bridge.HasWorkerIdentityFault)) return false;
            if (!TryFindTerminalMembers(reply.MatchTerminal, out var completed)) return false;
            var deliveries = new List<(DmeClient client, GameplayBridgeMessage message)>();
            foreach (var message in reply.Messages)
            {
                if (InRegistry && message.WorldId != (uint)World.WorldId) return false;
                // A released recipient may disappear while Rust's reply is in flight.
                // Reservation IDs prevent delivery to the next occupant of that slot.
                if (!_reservations.TryGetValue(message.ReservationId, out var recipient)) continue;
                var client = recipient.Client;
                if (message.WorldId != (uint)World.WorldId || message.PlayerId != (ushort)client.DmeId) return false;
                if (!CanUse(client) || !client.IsAuthenticated || client.IsDestroyed || client.Disconnected || client.Tcp?.Active != true ||
                    !client.DmeWorld.Clients.TryGetValue(client.DmeId, out var member) || member != client) continue;
                deliveries.Add((client, message));
            }
            foreach (var delivery in deliveries) delivery.client.EnqueueTcp(delivery.message.ToScertMessage());
            if (reply.MatchTerminal != null) NoteMatchFinished(reply.MatchTerminal);
            foreach (var r in completed) r.TerminalMatchId = reply.MatchTerminal.MatchId;
            if (_independentMatchCohorts && completed.Any(r => r.Client.DmeWorld == AdmissionWorld)) _admissionTerminal = true;
            NoteReceipts(reply);
            return true;
        }
        async Task RunWorldStreamAsync()
        {
            var cancellation = _worldStreamCancellation.Token;
            bool startup = true, withoutRefusedOptions = false;
            long? closedSince = null;
            long lastWarning = 0;
            string lastReadFailure = null;
            var lastHealthyCapabilities = _workerCapabilityNames;
            while (!cancellation.IsCancellationRequested)
            {
                if (!startup)
                {
                    try { await Task.Delay(TimeSpan.FromSeconds(1), cancellation); }
                    catch (OperationCanceledException) when (cancellation.IsCancellationRequested) { break; }
                }
                await ReleaseExpiredWorldStreamGapAsync();
                // Startup already read hello. A registry world is bound to one incarnation,
                // and a successful numbered resume proves it is still the same process.
                bool resuming; lock (_gate) resuming = _worldStreamResuming;
                bool reconnect = !InRegistry && !startup && !resuming;
                bool capabilitiesRead = startup;
                startup = false;
                bool acknowledged = false, unsupported = false, positions = false, voiceGroups = false;
                using var subscription = CancellationTokenSource.CreateLinkedTokenSource(cancellation);
                try
                {
                    if (reconnect && !withoutRefusedOptions)
                        capabilitiesRead = await RefreshWorkerCapabilitiesAsync(cancellation);
                    bool configured;
                    lock (_gate) configured = UsesFactionMatchmaking || _gameplayConfigured;
                    if (!configured && !await ConfigureGameplayAsync("world_stream_reconnect"))
                    {
                        withoutRefusedOptions = false;
                        continue;
                    }
                    GameplayWorldStreamPosition resumeAfter;
                    GameplayWorldSubscription options;
                    lock (_gate)
                    {
                        _worldSubscription = subscription;
                        positions = _supportsWorldStreamResume && !InRegistry;
                        resumeAfter = positions && _worldStreamResuming ? _worldStreamPosition : null;
                        voiceGroups = WantsVoiceGroups;
                        options = new GameplayWorldSubscription(positions, resumeAfter, voiceGroups,
                            _supportsControlPlaneRebind ? _controlPlane : null, _supportsWorkerDrain);
                    }
                    await _bridge.SubscribeWorldAsync((uint)World.WorldId, Id(), options, async reply =>
                    {
                        // Legacy hello and subscribe use separate sockets with no incarnation ID.
                        // Check again on acknowledgement, including the retry without refused
                        // options. A swap needs a fresh configuration and subscription.
                        if (!acknowledged && reconnect && VerifyWorkerCapabilities)
                            await RefreshWorkerCapabilitiesAsync(subscription.Token, confirm: true);
                        lock (_gate)
                        {
                            if (_disposed || cancellation.IsCancellationRequested) return;
                            if (!UsesFactionMatchmaking && !_gameplayConfigured)
                                throw new IOException("Gameplay worker lost its match configuration.");
                            if (InRegistry && _worldStreamHealthy && !HasWorldStreamLease)
                                throw new IOException("Gameplay world stream lease expired.");
                            // The worker was found replaced after this loop decided to resume. A new stream must not keep its players.
                            if (_worldStreamResuming && resumeAfter == null)
                                throw new IOException("Gameplay worker was replaced during the gap.");
                            bool first = !acknowledged; acknowledged = true;
                            AdvanceWorldStream(reply, first, resumeAfter);
                            if (!Route(reply)) throw new InvalidDataException("World stream recipient mismatch.");
                            ApplyVoiceGroups(reply);
                            NoteWorkerDraining(reply, first);
                            _lastWorldFrameTimestamp = _timeProvider.GetTimestamp();
                            if (first) _worldStreamAcknowledged = _lastWorldFrameTimestamp;
                            else if (_timeProvider.GetElapsedTime(_worldStreamAcknowledged, _lastWorldFrameTimestamp) >= _worldStreamProvenAfter)
                                _worldStreamBreaks = 0;
                            if (first && reconnect && VerifyWorkerCapabilities)
                            {
                                LogWorkerCapabilityChanges(lastHealthyCapabilities);
                                lastHealthyCapabilities = _workerCapabilityNames;
                            }
                            _worldStreamHealthy = true;
                            if (first && closedSince is long start && ReadyForAdmission)
                            {
                                if (lastReadFailure != null)
                                    Logger.Info($"Gameplay worker capability read recovered: {StreamScope} closed_seconds={(long)_timeProvider.GetElapsedTime(start, _lastWorldFrameTimestamp).TotalSeconds}; admission reopened");
                                lastReadFailure = null;
                                closedSince = null;
                            }
                            if (_worldStreamResuming)
                            {
                                _worldStreamResuming = false;
                                Logger.Warn($"Gameplay world stream resumed: after={resumeAfter?.Sequence.ToString() ?? "none"} gap_ms={(long)_timeProvider.GetElapsedTime(_worldStreamGapStarted).TotalMilliseconds} breaks={_worldStreamBreaks}; kept {_reservations.Count} reservations");
                            }
                            _firstWorldStream.TrySetResult(true);
                        }
                        await ObserveReceiptsAsync(reply, true);
                    }, subscription.Token);
                }
                catch (OperationCanceledException) when (cancellation.IsCancellationRequested) { break; }
                catch (WorkerCapabilityReadException error)
                {
                    // Only fresh streams reach discovery. Admission is still closed and
                    // there is no resume position or retained session to release.
                    lock (_gate) _gameplayConfigured = false;
                    long now = _timeProvider.GetTimestamp();
                    closedSince ??= now;
                    if (lastReadFailure != error.Message || _timeProvider.GetElapsedTime(lastWarning, now) >= TimeSpan.FromSeconds(30))
                    {
                        Logger.Warn($"Gameplay worker capability read failed: {StreamScope} reason={error.Message} closed_seconds={(long)_timeProvider.GetElapsedTime(closedSince.Value, now).TotalSeconds}; admission stays closed");
                        lastReadFailure = error.Message;
                        lastWarning = now;
                    }
                }
                catch (GameplayWorldResumeRefusedException)
                {
                    // Another worker process, or frames it no longer holds: the
                    // retained sessions cannot continue without a replication gap.
                    // Yet another process may answer the next subscription, so configure again.
                    lock (_gate) _gameplayConfigured = false;
                    await ReleaseWorldStreamReservationsAsync("worker could not replay the missed frames");
                }
                catch (Exception error) when (error is IOException || error is InvalidDataException || error is System.Net.Sockets.SocketException || error is OperationCanceledException)
                {
                    bool retained, expired; int count;
                    lock (_gate)
                    {
                        // Later attempts to reconnect are the same interruption.
                        if (_worldStreamHealthy) MagMetrics.Shared.WorldStreamInterrupted(MetricsWorld);
                        // Include the gap before the first failed hello, even across resume attempts.
                        if (VerifyWorkerCapabilities) closedSince ??= _timeProvider.GetTimestamp();
                        _worldStreamHealthy = false;
                        // The next connection may reach a restarted worker.
                        _gameplayConfigured = false;
                        // A refusal of the request itself, not of this world's state.
                        unsupported = !acknowledged && (error is InvalidDataException ||
                            error is GameplayWorldSubscriptionRefusedException { Reason: not "subscription_world_mismatch" });
                        if (positions && unsupported)
                        {
                            // A worker without positions refuses the request outright
                            // (for example after a rollback); stop asking this one for them.
                            _supportsWorldStreamResume = false;
                        }
                        // Likewise a worker rolled back below voice_groups_v1 refuses the request.
                        if (voiceGroups && unsupported) _supportsVoiceGroups = false;
                        retained = RetainThroughWorldStreamGap(error, out expired);
                        count = _reservations.Count;
                    }
                    if (InRegistry && error is GameplayWorkerIdentityException)
                        _firstWorldStream.TrySetException(error);
                    string failure = DescribeStreamFailure(error, acknowledged) + (expired ? "; resume grace expired" : "");
                    if (retained)
                        Logger.Warn($"Gameplay world stream interrupted: {StreamScope} {failure}; keeping {count} reservations while it resumes after frame {_worldStreamPosition?.Sequence}");
                    else
                        await ReleaseWorldStreamReservationsAsync(failure);
                    if (InRegistry && _bridge.HasWorkerIdentityFault) break;
                }
                finally { lock (_gate) if (_worldSubscription == subscription) _worldSubscription = null; }
                // A worker that refuses what it has just listed is tried once without it.
                withoutRefusedOptions = unsupported && capabilitiesRead;
            }
        }
        /// <summary>Which worker and world a log line is about.</summary>
        string StreamScope => $"worker={_options.WorkerId ?? "legacy"} world={World?.WorldId.ToString(System.Globalization.CultureInfo.InvariantCulture) ?? "none"}";
        /// <summary>A stream failure for the log: its type, whether the subscription was acknowledged,
        /// and the reason. Every message is Horizon's own text, or a worker refusal code it validated.</summary>
        static string DescribeStreamFailure(Exception error, bool acknowledged) =>
            $"failure={error.GetType().Name} stage={(acknowledged ? "frame" : "subscribe")} " +
            (error is GameplayWorldSubscriptionRefusedException refused ? $"refusal={refused.Reason}" : $"reason=\"{error.Message}\"");
        /// <summary>Called with _gate held. A worker that announced its drain admits no one;
        /// close admission here at once instead of waiting for refused reserves.</summary>
        /// <remarks>Only an <paramref name="acknowledgement"/> without the mark ends the drain: it states the
        /// answering process as it is now, and a process that drains never stops doing so. A later frame
        /// without the mark proves nothing, because a resume replays frames from before the drain. A worker
        /// without worker_drain_v1 is not asked for the mark, but it cannot be the one that drained.</remarks>
        void NoteWorkerDraining(GameplayBridgeResponse reply, bool acknowledgement)
        {
            if (reply.WorkerDraining == _workerDraining || !reply.WorkerDraining && !acknowledgement) return;
            _workerDraining = reply.WorkerDraining;
            Logger.Warn(_workerDraining
                ? $"Gameplay worker draining: {StreamScope} reservations={_reservations.Count}; admission closed until the worker is replaced"
                : $"Gameplay worker replaced after its drain: {StreamScope}; its admission is open again");
        }
        /// <summary>Check a frame's position. Called with _gate held. The first reply of a
        /// subscription is its acknowledgement, which names the position the next frame
        /// follows; every later frame must be exactly the next one.</summary>
        void AdvanceWorldStream(GameplayBridgeResponse reply, bool acknowledgement, GameplayWorldStreamPosition resumeAfter)
        {
            var position = reply.WorldStream;
            if (acknowledgement)
            {
                if (resumeAfter != null && position != resumeAfter)
                    throw new InvalidDataException("World stream resumed at another position.");
                _worldStreamPosition = position;
                return;
            }
            if (_worldStreamPosition == null)
            {
                if (position != null) throw new InvalidDataException("World stream position without an acknowledgement.");
                return;
            }
            if (position == null || position.Epoch != _worldStreamPosition.Epoch || position.Sequence != _worldStreamPosition.Sequence + 1)
                throw new InvalidDataException("World stream sequence gap.");
            _worldStreamPosition = position;
        }
        /// <summary>Decide whether a broken stream keeps its reservations. Called with _gate
        /// held. Only a transport break of a numbered stream can resume, and only within the
        /// grace period; data and identity faults, and a restarted worker, release at once.
        /// A stream that breaks before it has proved healthy continues the same interruption.</summary>
        bool RetainThroughWorldStreamGap(Exception error, out bool expired)
        {
            expired = false;
            bool resumable = !InRegistry && !_disposed && _supportsWorldStreamResume && _worldStreamPosition != null &&
                !(error is InvalidDataException) && !(error is GameplayWorldSubscriptionRefusedException) &&
                !(error is GameplayWorkerIdentityException);
            if (!resumable) return false;
            if (_worldStreamBreaks == 0) _worldStreamGapStarted = _timeProvider.GetTimestamp();
            // Further failures to reconnect are the same break.
            if (!_worldStreamResuming) _worldStreamBreaks++;
            expired = _timeProvider.GetElapsedTime(_worldStreamGapStarted) >= _worldStreamResumeGrace;
            _worldStreamResuming = !expired;
            return !expired;
        }
        async Task ReleaseExpiredWorldStreamGapAsync()
        {
            bool replaced, expired;
            lock (_gate)
            {
                // GameplayConfigurationLost drops the position: another process answered during the gap.
                replaced = _worldStreamResuming && _worldStreamPosition == null;
                expired = _worldStreamResuming && _timeProvider.GetElapsedTime(_worldStreamGapStarted) >= _worldStreamResumeGrace;
            }
            if (replaced || expired) await ReleaseWorldStreamReservationsAsync(replaced ? "worker replaced during the gap" : "resume grace expired");
        }
        async Task ReleaseWorldStreamReservationsAsync(string cause)
        {
            Reservation[] affected;
            lock (_gate)
            {
                _worldStreamHealthy = false;
                _worldStreamResuming = false;
                _worldStreamBreaks = 0;
                _worldStreamPosition = null;
                // Its players are gone, and the next worker process was never told the formation.
                _formationLost = true;
                affected = _reservations.Values.ToArray();
                foreach (var reservation in affected) { reservation.Invalidated = true; reservation.ReleaseReason = "world_stream_gap"; }
            }
            Logger.Warn($"Gameplay world stream interrupted: {StreamScope} {cause}; releasing {affected.Length} affected reservations");
            // A successful socket write does not prove client receipt. Without a
            // replay we end affected sessions instead of resuming after an unknown
            // replication gap. Fresh joins use fresh identities.
            await ReleaseReservationsAsync(affected);
        }
        async Task RunEvents(ChannelReader<(Reservation reservation, object message)> reader, bool resultsOnly)
        {
            await foreach (var item in reader.ReadAllAsync())
            {
                if (item.message is AdminKillWork adminKill)
                {
                    await RunAdminKillAsync(item.reservation, adminKill);
                    continue;
                }
                lock (_gate)
                {
                    if (!Current(item.reservation) || item.reservation.Invalidated) continue;
                    if (!resultsOnly && IsArchivedTransport(item.reservation))
                    {
                        _resultsEvents.Writer.TryWrite(item);
                        continue;
                    }
                }
                var elapsed = Stopwatch.StartNew();
                var reply = await RequestEventWithReplayAsync(item.reservation, item.message);
                lock (_gate)
                {
                    var reservation = item.reservation; var client = reservation.Client;
                    bool current = Current(reservation) && CanUse(client) && client.IsAuthenticated && !client.IsDestroyed && !client.Disconnected &&
                        client.Tcp?.Active == true && client.DmeWorld.Clients.TryGetValue(client.DmeId, out var member) && member == client;
                    // A missing response cannot tell us whether Rust committed the event.
                    // Keep the authenticated transport; never retry an uncertain shot.
                    if (reply == null || reply.IsTransientFailure)
                    {
                        _rewardRetry = true; _selectionRetry = true;
                        Logger.Warn($"Gameplay bridge event unanswered: player={client.DmeId} failure={reply?.Failure.ToString() ?? "Unavailable"} elapsed_ms={elapsed.ElapsedMilliseconds}; retaining authenticated reservation without further retry");
                        continue;
                    }
                    // Peer damage/life was committed by Rust even if the sender left
                    // while the request awaited. Route each still-current recipient.
                    if (!Route(reply))
                    {
                        if (current) { reservation.Invalidated = true; reservation.ReleaseReason = reply.Failure == GameplayBridgeFailure.None && !reply.Ok ? "rust_rejection" : "invalid_bridge_reply"; }
                        Logger.Warn($"Gameplay bridge event refused: player={client.DmeId} failure={reply.Failure} error={reply.Error ?? "none"} elapsed_ms={elapsed.ElapsedMilliseconds}; invalidating current reservation");
                        continue;
                    }
                    if (current) reservation.Deadline = DateTime.UtcNow.AddSeconds(120);
                }
                await ObserveReceiptsAsync(reply, true);
            }
        }
        /// <summary>Send one client event. A worker with event_replay_v1 applies an event ID
        /// once and answers repeats with the same reply, so an unanswered event is sent
        /// again with its original ID, in order, before any later event of this queue.
        /// Without that capability a repeat could apply an uncertain shot twice.</summary>
        async Task<GameplayBridgeResponse> RequestEventWithReplayAsync(Reservation reservation, object message)
        {
            var reply = await _bridge.RequestEventAsync(message);
            for (int attempt = 2; attempt <= EventAttempts && (reply == null || reply.IsTransientFailure); attempt++)
            {
                lock (_gate) if (!_supportsEventReplay || _disposed || !Current(reservation) || reservation.Invalidated) break;
                Logger.Warn($"Gameplay bridge event unanswered: failure={reply?.Failure.ToString() ?? "Unavailable"}; resending it with the same request ID (attempt {attempt} of {EventAttempts})");
                await Task.Delay(EventRetryDelay);
                reply = await _bridge.RequestEventAsync(message);
            }
            return reply;
        }
        bool IsCurrentRefreshOwner(GameplayLoadoutRefreshTarget target)
        {
            return ReadyForGameplay && World != null &&
                _reservations.TryGetValue(target.ReservationId, out var owner) && IsLiveCohort(owner) && owner.Accepted && !owner.Invalidated &&
                owner.Deadline > DateTime.UtcNow && owner.Client != null && !owner.Client.IsDestroyed && !owner.Client.Disconnected &&
                target.MatchesOwner(owner.Id, (uint)World.WorldId, (ushort)owner.Client.DmeId, owner.Account, owner.CharacterId);
        }
        GameplayAdmissionLoadouts ProjectCurrentLoadouts(GameplayLoadoutRefreshTarget target)
        {
            var character = _store.ReadForAccount(target.AccountId).SingleOrDefault(row => row.Id == target.CharacterId);
            if (character == null || _store.LoadoutCatalog == null) throw new InvalidDataException("Current Armory catalog or character unavailable.");
            return GameplayLoadoutAdmission.Project(character, character.ToRecord(), _store.LoadoutCatalog, _admissionCapabilities.LoadoutLayoutChanges);
        }
        public bool SupportsLoadoutLayoutChanges
        {
            get { lock (_gate) return _applicationId == 20231 && _admissionCapabilities.LoadoutLayoutChanges && ReadyForGameplay; }
        }
        public void ArmoryLoadoutCommitted(string account, uint characterId)
        {
            lock (_gate)
            {
                if (_disposed || World == null) return;
                var owner = _reservations.Values.FirstOrDefault(row => IsLiveCohort(row) &&
                    string.Equals(row.Account, account, StringComparison.Ordinal) && row.CharacterId == characterId);
                if (owner == null) return; // The next admission reads the latest durable record.
                var target = new GameplayLoadoutRefreshTarget(owner.Id, (uint)World.WorldId, (ushort)owner.Client.DmeId, owner.Account, owner.CharacterId);
                _loadoutRefreshes.Schedule(target, DateTime.UtcNow, IsCurrentRefreshOwner, ProjectCurrentLoadouts);
                StartLoadoutRefreshPump();
            }
        }
        void StartLoadoutRefreshPump()
        {
            lock (_gate)
            {
                if (_disposed || !_loadoutRefreshWorker.IsCompleted || !_loadoutRefreshes.HasDue(DateTime.UtcNow)) return;
                _loadoutRefreshWorker = Task.Run(PumpLoadoutRefreshesAsync);
            }
        }
        async Task PumpLoadoutRefreshesAsync()
        {
            // Keep refresh RPCs off the game tick. Each RPC has the bridge's two
            // second deadline; cancellation stops before another request starts.
            for (int batch = 0; batch < 8 && !_loadoutRefreshCancellation.IsCancellationRequested; batch++)
            {
                GameplayLoadoutRefreshRequest request = null;
                try
                {
                    request = _loadoutRefreshes.TakeDue(DateTime.UtcNow, IsCurrentRefreshOwner, ProjectCurrentLoadouts);
                    if (request == null) return;
                    // Release may win after this check. Rust also checks the exact
                    // reservation and revision, so an already-sent old request cannot
                    // modify the actor that later occupies its player slot.
                    if (!_loadoutRefreshes.StillCurrent(request, IsCurrentRefreshOwner))
                    { _loadoutRefreshes.Complete(request, DateTime.UtcNow, false, false, IsCurrentRefreshOwner); continue; }
                    var reply = await _bridge.RequestControlAsync(request);
                    lock (_gate)
                    {
                        if (_disposed || _loadoutRefreshCancellation.IsCancellationRequested) return;
                        bool routed = Route(reply);
                        _loadoutRefreshes.Complete(request, DateTime.UtcNow, routed, reply?.IsTransientFailure == true, IsCurrentRefreshOwner);
                        if (routed)
                        {
                            // Use the normal Hello/outbox settlement paths rather
                            // than holding this bounded pump on other receipt RPCs.
                            if (reply.LoadoutSelections.Count > 0) _selectionRetry = true;
                            if (reply.Rewards.Count > 0) _rewardRetry = true;
                        }
                    }
                }
                catch (Exception error)
                {
                    Logger.Error($"Active Armory refresh failed: player={request?.PlayerId} revision={request?.Revision} error={error.GetType().Name}");
                    if (request != null) _loadoutRefreshes.Complete(request, DateTime.UtcNow, false, false, IsCurrentRefreshOwner);
                }
            }
        }
        bool IsCurrentLoadoutOwner(GameplayLoadoutSelection action)
        {
            return !_disposed && World != null && _reservations.TryGetValue(action.ReservationId, out var owner) && IsLiveCohort(owner) &&
                !owner.Invalidated && owner.Accepted && owner.Client != null &&
                action.MatchesOwner(owner.Id, (uint)World.WorldId, (ushort)owner.Client.DmeId, owner.Account, owner.CharacterId);
        }
        async Task SettleLoadoutSelectionsAsync(GameplayBridgeResponse reply)
        {
            if (reply?.Ok != true) return;
            await _loadoutSelectionSettlement.WaitAsync();
            try
            {
                var actions = new Queue<GameplayLoadoutSelection>(reply.LoadoutSelections);
                var seen = new HashSet<(string, ulong)>();
                bool retry = false;
                int remaining = 64; // Bounded acknowledgements even if the peer repeats an uncleared receipt.
                while (actions.Count > 0 && remaining-- > 0)
                {
                    lock (_gate) if (_disposed && _independentMatchCohorts) return;
                    var action = actions.Dequeue();
                    if (!seen.Add((action.SelectionId, action.Revision))) { retry = true; continue; }
                    string status = _loadoutSelections.Settle(action, DateTime.UtcNow, IsCurrentLoadoutOwner,
                        selection => _store.SaveLastUsedLoadoutForAccount(selection.AccountId, selection.CharacterId, selection.InventoryIndex, selection.LayoutRevision));
                    if (status == null) { retry = true; continue; }
                    lock (_gate) _receipts.Settle(GameplayReceiptLedger.SelectionKey(action));
                    var ack = await _bridge.RequestLoadoutSelectionSettlementAsync(new { v = 2, request_id = Id(), op = "loadout_selection_settled",
                        reservation_id = action.ReservationId, world_id = action.WorldId, player_id = action.PlayerId,
                        selection_id = action.SelectionId, revision = action.Revision, status });
                    lock (_gate)
                    {
                        if (!Route(ack)) retry = true;
                        else
                        {
                            foreach (var next in ack.LoadoutSelections) actions.Enqueue(next);
                            if (ack.Rewards.Count > 0) _rewardRetry = true;
                        }
                    }
                }
                lock (_gate) _selectionRetry = (_independentMatchCohorts && _selectionRetry) || retry || actions.Count > 0;
            }
            finally { _loadoutSelectionSettlement.Release(); }
        }
        async Task SettleRewardsAsync(GameplayBridgeResponse reply)
        {
            if (reply?.Ok != true || reply.Rewards.Count == 0) return;
            await _rewardAcknowledgements.WaitAsync();
            try
            {
                var offered = new List<(GameplayReward reward, Reservation owner, string refusal)>();
                var unknown = new List<string>();
                lock (_gate)
                {
                    // Validate each reward against authenticated admission,
                    // never an account name supplied by a gameplay/client packet alone.
                    foreach (var reward in reply.Rewards)
                    {
                        // No one is left to credit. It stays with the worker, and the others are settled.
                        if (!_rewardOwners.TryGetValue(reward.ReservationId, out var owner)) unknown.Add(reward.ReservationId);
                        else offered.Add((reward, owner, AdmissionRefusal(reward, owner)));
                    }
                    LogUnknownRewardOwners(unknown);
                }
                // Characters with a refused reward in this list, and its match. Their later rewards of that match wait
                // behind it, because their order counts: the fraction of a point carries over, and nothing is stored
                // after the result. Everything else is settled, also what they earned in another match.
                // The worker keeps the refused one, so the next list tries it again, but in a backlog, whose lists
                // follow each other at once, only after a second.
                var held = new HashSet<(string account, uint character, string match)>();
                if (DateTime.UtcNow >= _nextRefusedRewardTry)
                {
                    _justRefusedRewards.Clear();
                    _nextRefusedRewardTry = DateTime.UtcNow.AddSeconds(1);
                }
                void Hold(GameplayReward reward, Reservation owner, string reason)
                {
                    held.Add((owner.Account, owner.CharacterId, reward.MatchId));
                    if (!_justRefusedRewards.Add(reward.RewardId)) return;
                    LogRefusedReward(reward, owner, reason);
                }
                bool failed = false; bool pending = false;
                var settled = new HashSet<string>(StringComparer.Ordinal); bool moved = false;
                foreach (var (reward, owner, refusal) in offered)
                {
                    lock (_gate) if (_disposed && _independentMatchCohorts) return;
                    if (held.Contains((owner.Account, owner.CharacterId, reward.MatchId))) continue;
                    if (refusal != null || _justRefusedRewards.Contains(reward.RewardId)) { Hold(reward, owner, refusal); continue; }
                    try
                    {
                        // Replacement reservations share the surviving round's native XP carry and result basis.
                        // Serialize the durable apply against admission, then release the
                        // gate before acknowledging it to Rust over the network.
                        ProgressionRewardOutcome result;
                        await _rewardSettlement.WaitAsync();
                        try
                        {
                            result = _store.ApplyRewardForAccount(owner.Account, owner.CharacterId, reward.RewardId,
                                $"world-{reward.WorldId}-{reward.MatchId}", reward.Kind, checked((int)reward.Units), reward.Leadership, reward.Frago);
                            if (result.Result == MagNetResult.Success)
                                DurableProgressionCommitted?.Invoke(owner.Account, owner.CharacterId);
                        }
                        finally { _rewardSettlement.Release(); }
                        if (result.Result != MagNetResult.Success) { Hold(reward, owner, result.Reason); continue; }
                        lock (_gate) _receipts.Settle(GameplayReceiptLedger.RewardKey(reward));
                        // Publish the latest account record, not an older receipt snapshot.
                        // A missed notification is also repaired by the next0238 query.
                        Action<MagCharacterRecord> notify = null;
                        if (result.ShouldNotifyCharacterRecord)
                        {
                            lock (_gate)
                            {
                                var currentOwner = _reservations.Values.FirstOrDefault(r => IsLiveCohort(r) && !r.Invalidated &&
                                    r.Account == owner.Account && r.CharacterId == owner.CharacterId);
                                var callback = currentOwner?.Notify ?? owner.Notify;
                                if (callback != null && _notifiedRewards.Add(reward.RewardId)) notify = callback;
                            }
                        }
                        // A character purged meanwhile has no record left to publish.
                        if (notify != null && _store.ReadCharacter(owner.Account, owner.CharacterId) is { } current)
                            notify(current.ToRecord());
                        var request = new Dictionary<string, object> {
                            ["v"] = 2, ["request_id"] = Id(), ["op"] = "progression_committed", ["reservation_id"] = owner.Id,
                            ["world_id"] = reward.WorldId, ["player_id"] = reward.PlayerId, ["reward_id"] = reward.RewardId,
                            ["progression"] = new { experience = (uint)result.Experience, level = result.Level, skill_points = result.SkillPoints },
                            ["match_experience"] = (uint)result.MatchExperience
                        };
                        if (result.MatchFragoPoints is int fragoPoints) request["match_frago_points"] = (uint)fragoPoints;
                        if (result.Leadership is LeadershipRewardOutcome leadership)
                        {
                            request["leadership"] = new GameplayLeadershipRecord(leadership);
                            if (leadership.MatchLeadershipPoints is uint matchPoints) request["match_leadership_points"] = matchPoints;
                        }
                        var ack = await _bridge.RequestProgressionAsync(request);
                        bool ackRouted;
                        lock (_gate) { ackRouted = Route(ack); if (!ackRouted) failed = true; else pending = ack.Rewards.Count > 0; }
                        settled.Add(reward.RewardId);
                        moved = ackRouted && ack.Rewards.All(next => !settled.Contains(next.RewardId));
                        if (ackRouted) await ObserveLoadoutSelectionsAsync(ack);
                        Logger.Info($"Gameplay reward committed: player={owner.Client.DmeId} kind={reward.Kind} units={reward.Units} xp={result.Experience} level={result.Level} skill_points={result.SkillPoints} match_xp={result.MatchExperience} duplicate={result.Duplicate}");
                    }
                    // The database works, but it can't read or change this character.
                    catch (Exception e) when (e is InvalidDataException || e is CharacterStoreConflictException)
                    { Hold(reward, owner, $"{e.GetType().Name}: {e.Message}"); }
                    // The database itself fails, and it would for every other character.
                    catch (Exception e) when (e is IOException || e is UnauthorizedAccessException)
                    { failed = true; Logger.Warn($"Gameplay reward persistence deferred: player={owner.Client.DmeId} error={e.GetType().Name}"); break; }
                }
                lock (_gate)
                {
                    bool full = reply.Rewards.Count >= RewardsPerReply;
                    _rewardRetry = (_independentMatchCohorts && _rewardRetry) || failed || pending || held.Count > 0 || unknown.Count > 0;
                    // The list was full and the worker holds more: a backlog, which players wait for at the results
                    // screen. Ask again at once, also past refused rewards, as long as others were settled and are no
                    // longer offered. A failure, or a list with nothing to settle, keeps the pause.
                    if (_independentMatchCohorts && !failed && pending && moved && full)
                        _nextRewardPoll = DateTime.MinValue;
                    else _justRefusedRewards.Clear();
                    if (full && !failed && settled.Count == 0) LogBlockedRewards(held.Select(entry => (entry.account, entry.character)).Distinct().Count(), unknown.Count);
                }
            }
            finally { _rewardAcknowledgements.Release(); }
        }
        public async Task TickAsync()
        {
            if (InRegistry || _sharedDme) throw new InvalidOperationException("The DME owner runs the shared DME server tick.");
            if (!await MaintainWorldAsync()) return;
            await DmeProgram.TcpServer.HandleIncomingMessages();
            var clients = ClientsForTick();
            await Task.WhenAll(clients.Select(client => client.HandleIncomingMessages()));
            await DmeProgram.TcpServer.HandleOutgoingMessages();
            foreach (var client in clients) client.HandleOutgoingMessages();
        }
        public async Task TickWorldAsync(bool flushOutput = true)
        {
            if (!InRegistry && !_sharedDme) throw new InvalidOperationException("Only a configured or shared world has an owner tick.");
            if (!await MaintainWorldAsync()) return;
            var clients = ClientsForTick();
            await Task.WhenAll(clients.Select(client => client.HandleIncomingMessages()));
            if (flushOutput)
                foreach (var client in clients) client.HandleOutgoingMessages();
        }
        /// <summary>Flush worker application output after the shared TCP server sends its SCERT control output.</summary>
        public void FlushWorldOutput()
        {
            if (!InRegistry && !_sharedDme) throw new InvalidOperationException("Only a configured or shared world has an owner tick.");
            foreach (var client in ClientsForTick()) client.HandleOutgoingMessages();
        }
        DmeClient[] ClientsForTick()
        {
            lock (_gate) return _disposed ? Array.Empty<DmeClient>() : _reservations.Values.Select(r => r.Client).ToArray();
        }
        async Task<bool> MaintainWorldAsync()
        {
            lock (_gate) if (_disposed || !_ready) return false;
            StartLoadoutRefreshPump();
            StartProgressionRefreshPump();
            await ScheduleBridgeMaintenanceAsync();
            Reservation[] release;
            lock (_gate)
            {
                if (_disposed) return false;
                release = _reservations.Values.Where(r => r.Invalidated || r.Deadline <= DateTime.UtcNow || r.Client.IsDestroyed || r.Client.Disconnected ||
                    (r.Claimed && r.Client.Tcp != null && !r.Client.Tcp.Active)).ToArray();
                if (InRegistry && release.Length > 0 && _worldCleanupWorker.IsCompleted)
                    _worldCleanupWorker = Task.Run(() => ReleaseReservationsAsync(release));
            }
            if (!InRegistry)
            {
                await ReleaseReservationsAsync(release);
                SendQueueNotices();
            }
            StartMatchmakingPump();
            return true;
        }
        Task ReleaseAsync(Reservation r) => ReleaseReservationAsync(r, true);

        async Task ReleaseReservationAsync(Reservation r, bool notifyGameplay)
        {
            PendingRelease pending = null;
            bool defer;
            lock (_gate)
            {
                // Only a definitive pre-admission refusal proves this identity
                // could never own a reward, even if local teardown won the race.
                if (!notifyGameplay) _rewardOwners.Remove(r.Id);
                if (!Current(r)) return;
                defer = InRegistry || IsResultsCohort(r);
                // An admission that never completed is counted as one, not as a player leaving.
                if (r.Accepted)
                    MagMetrics.Shared.Released(MetricsWorld, r.TerminalMatchId != null || IsResultsCohort(r), ReleaseCause(r));
                r.Invalidated = true;
                _reservations.Remove(r.Id);
                r.QueueSession = null;
                r.QueueRequest = null;
                _loadoutSelections.Forget(r.Id);
                _loadoutRefreshes.Forget(r.Id);
                _progressionRefreshes.Remove(r.Id);
                if (r.Client != null) { _voiceBudget.Forget(r.Client.DmeId); Server.Dme.SquadRequestDecision.Forget(_squadRequestAllowance, r.Client.DmeId); }
                if (notifyGameplay)
                {
                    pending = new PendingRelease { Reservation = r, RequestId = Id() };
                    _pendingReleases.Add(r.Id, pending);
                }
                r.Client.DmeWorld.Manager.RemoveClient(r.Client);
                r.Client.DmeWorld.RemoveLocalClient(r.Client);
            }
            Logger.Warn($"Gameplay reservation released: {StreamScope} player={r.Client.DmeId} reason={ReleaseCause(r)}");
            // The port is free again only once the transport has stopped.
            try { await r.Client.Stop(); }
            finally { r.PortLease?.Dispose(); }
            if (!defer && pending != null) await RetryReleaseAsync(pending);
        }
        static string ReleaseCause(Reservation r) =>
            r.ReleaseReason ?? (r.Deadline <= DateTime.UtcNow ? "application_inactivity" : "transport_closed");
        async Task RetryReleaseAsync(PendingRelease pending)
        {
            lock (_gate)
            {
                if (!_pendingReleases.TryGetValue(pending.Reservation.Id, out var current) || current != pending ||
                    pending.InFlight || pending.NextAttempt > DateTime.UtcNow) return;
                pending.InFlight = true;
            }
            try
            {
                var reply = await _bridge.RequestReleaseAsync(new { v = 2, request_id = pending.RequestId, op = "release", reservation_id = pending.Reservation.Id });
                bool routed;
                lock (_gate)
                {
                    routed = Route(reply);
                    if (routed)
                    {
                        _pendingReleases.Remove(pending.Reservation.Id);
                        pending.Reservation.ReleaseSettled = DateTime.UtcNow;
                    }
                    else
                    {
                        var now = DateTime.UtcNow;
                        bool transient = reply == null || reply.IsTransientFailure;
                        _rewardRetry = true;
                        if (transient)
                        {
                            pending.NextAttempt = now.AddSeconds(1);
                            Logger.Warn($"Gameplay release acknowledgement pending: player={pending.Reservation.Client.DmeId} retry=True failure={reply?.Failure.ToString() ?? "Unavailable"}");
                        }
                        else
                        {
                            // Rust answered but did not acknowledge (for example a reservation it
                            // already evicted). Never hold the account's admission forever.
                            pending.FirstRejected ??= now;
                            var next = NextRejectedReleaseAttempt(pending.FirstRejected.Value, now);
                            if (next == null)
                            {
                                _pendingReleases.Remove(pending.Reservation.Id);
                                pending.Reservation.ReleaseSettled = now;
                                Logger.Warn($"Gameplay release abandoned after rejection grace: player={pending.Reservation.Client.DmeId} error={reply.Error ?? "none"} failure={reply.Failure}");
                            }
                            else
                            {
                                pending.NextAttempt = next.Value;
                                Logger.Warn($"Gameplay release acknowledgement pending: player={pending.Reservation.Client.DmeId} retry=Rejected error={reply.Error ?? "none"} failure={reply.Failure} next_s={(int)RejectedReleaseRetryInterval.TotalSeconds}");
                            }
                        }
                    }
                }
                await ObserveReceiptsAsync(reply, routed);
            }
            finally { lock (_gate) pending.InFlight = false; }
        }
        public async ValueTask DisposeAsync()
        {
            lock (_gate) { if (_disposed) return; _disposed = true; _ready = false; foreach (var r in _reservations.Values) r.Invalidated = true; }
            await StopFactionMatchmakingAsync();
            _loadoutRefreshCancellation.Cancel();
            Task refresh; lock (_gate) refresh = Task.WhenAll(_loadoutRefreshWorker, _progressionRefreshWorker);
            try { await refresh.WaitAsync(TimeSpan.FromSeconds(3)); }
            catch (TimeoutException) { Logger.Error("Gameplay character refresh disposal exceeded its bounded RPC deadline."); }
            _worldStreamCancellation.Cancel(); await _worldStreamWorker;
            try { await Task.WhenAll(_receiptWorker, _releaseWorker, _worldCleanupWorker, _rewardOwnerWorker).WaitAsync(TimeSpan.FromSeconds(5)); }
            catch (TimeoutException) { Logger.Error("Gameplay outbox disposal exceeded its bounded bridge deadline."); }
            _events.Writer.TryComplete(); _resultsEvents.Writer.TryComplete();
            await Task.WhenAll(_worker, _resultsEventWorker);
            Reservation[] release; lock (_gate) release = _reservations.Values.ToArray();
            await ReleaseReservationsAsync(release);
            if (_started && _independentMatchCohorts) await FlushRetiredReleasesAsync();
            if (World != null) await World.Stop();
            if (_ownsIntegratedDme)
            {
                DmeProgram.Managers.Remove(_applicationId);
                await DmeProgram.TcpServer.Stop();
                if (DmeProgram.LocalGameplay == this) DmeProgram.LocalGameplay = null;
            }
        }
    }
}
