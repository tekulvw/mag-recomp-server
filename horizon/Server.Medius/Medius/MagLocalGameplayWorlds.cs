using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Threading;
using System.Threading.Tasks;
using DotNetty.Common.Internal.Logging;
using RT.Models;
using RT.Models.MAG;
using DmeClient = Server.Dme.Models.ClientObject;
using DmeProgram = Server.Dme.Program;

namespace Server.Medius
{
    /// <summary>One optional extra local world: the lobby game type it serves (v1.0 0..3, or the internal
    /// Escalation type 4 or Interdiction type 5), its admin name and how to create its host (a fresh one for each start attempt).</summary>
    public sealed record MagExtraWorldSpec(int GameType, string Name, Func<LocalDmeHost> Create);

    /// <summary>
    /// Local gameplay worlds on one integrated DME, chosen by game type: the main world (the one
    /// <c>MAG_LOCAL_DME</c> always served) and at most one more world per other mode, each with its own
    /// gameplay worker. A queue join goes to the world serving its requested mode; the main world keeps
    /// its own admission (a direct join, or its faction matchmaking). DME clients reach the world whose
    /// DME world they joined. Built only when an extra world is configured (see
    /// <see cref="ExtraWorldSettings"/>); without one Medius runs the single <see cref="LocalDmeHost"/>
    /// exactly as before.
    /// </summary>
    /// <remarks>Each extra world is optional at runtime: when its worker cannot be reached the main world
    /// and the other extra worlds still start, joins for that mode are refused with the ordinary no-world
    /// result (2, which 2.12 players see as "queue disabled") and logged, and that world is started again every <see cref="RetryInterval"/>.</remarks>
    public sealed class MagLocalGameplayWorlds : IMagGameplayLobby, Server.Dme.ILocalGameplaySink, IAsyncDisposable
    {
        static readonly IInternalLogger Logger = InternalLoggerFactory.GetInstance<MagLocalGameplayWorlds>();
        public static readonly TimeSpan RetryInterval = TimeSpan.FromSeconds(10);
        readonly object _gate = new();
        readonly ExtraWorld[] _extras;
        readonly Dictionary<string, JoinIntent> _joinIntents = new(StringComparer.Ordinal);

        // The fence is read under individual host gates. Never take the worlds gate
        // there: replacing an intent also cancels work owned by those hosts.
        sealed class JoinIntent
        {
            public MagMlsSession Session;
            public MagJoinGameRequest Request;
            public string Account;
            public uint Character;
            public Func<bool> Connected;
            public int Current = 1, Completed;
            public bool Alive => Connected() && Session.State == MagMlsSession.SessionState.Ready &&
                !Session.IsExpired(DateTime.UtcNow) && Session.AuthenticatedAccount == Account && Session.CharacterId == Character;
        }
        readonly IPAddress _address;
        readonly uint? _protocol;
        readonly MagDmePortBudget _portBudget;
        readonly int _applicationId;
        Server.Dme.MediusManager _manager;
        bool _started, _disposed, _transportStarted;

        // One extra world's start state; every field is guarded by _gate.
        sealed class ExtraWorld
        {
            public MagExtraWorldSpec Spec;
            public LocalDmeHost Host;
            public Task Start = Task.CompletedTask;
            public DateTime NextAttempt = DateTime.MinValue;
        }

        /// <summary>The world every mode without an extra world uses.</summary>
        public LocalDmeHost Main { get; }
        /// <summary>The v1.0 lobby game types the extra worlds serve, in configuration order.</summary>
        public IReadOnlyList<int> ExtraGameTypes { get; }

        /// <summary>One extra world for <paramref name="extraGameType"/> (the original two-world form).</summary>
        public MagLocalGameplayWorlds(LocalDmeHost main, int extraGameType, Func<LocalDmeHost> createExtra,
            int applicationId, IPAddress advertisedAddress, uint? gameplayProtocol, MagDmePortBudget portBudget) :
            this(main, new[] { new MagExtraWorldSpec(extraGameType, ExtraWorldMode.NameOf(extraGameType),
                createExtra ?? throw new ArgumentNullException(nameof(createExtra))) },
                applicationId, advertisedAddress, gameplayProtocol, portBudget) { }

        public MagLocalGameplayWorlds(LocalDmeHost main, IReadOnlyList<MagExtraWorldSpec> extras,
            int applicationId, IPAddress advertisedAddress, uint? gameplayProtocol, MagDmePortBudget portBudget)
        {
            Main = main ?? throw new ArgumentNullException(nameof(main));
            if (extras == null || extras.Count == 0) throw new ArgumentException("At least one extra world is required.", nameof(extras));
            if (extras.Any(extra => extra == null || extra.Create == null || string.IsNullOrEmpty(extra.Name)))
                throw new ArgumentException("Every extra world needs a name and a factory.", nameof(extras));
            if (extras.Any(extra => extra.GameType < 0 || extra.GameType > MagMatchProfile.InterdictionGameType)) throw new ArgumentOutOfRangeException(nameof(extras));
            if (extras.Select(extra => extra.GameType).Distinct().Count() != extras.Count)
                throw new ArgumentException("Each mode may have one extra world.", nameof(extras));
            _extras = extras.Select(spec => new ExtraWorld { Spec = spec }).ToArray();
            ExtraGameTypes = Array.AsReadOnly(extras.Select(extra => extra.GameType).ToArray());
            _applicationId = applicationId;
            _address = advertisedAddress ?? throw new ArgumentNullException(nameof(advertisedAddress));
            _protocol = gameplayProtocol;
            _portBudget = portBudget ?? MagDmePortBudget.Unbounded();
        }

        /// <summary>The extra world serving <paramref name="gameType"/> while it is started, else null.</summary>
        public LocalDmeHost ExtraFor(int gameType)
        {
            lock (_gate) return _extras.FirstOrDefault(extra => extra.Spec.GameType == gameType)?.Host;
        }

        // Started extra worlds with their names, in configuration order.
        (MagExtraWorldSpec Spec, LocalDmeHost Host)[] StartedExtras()
        {
            lock (_gate) return _extras.Where(extra => extra.Host != null).Select(extra => (extra.Spec, extra.Host)).ToArray();
        }

        /// <summary>Owns the integrated DME (as <see cref="LocalDmeHost.StartAsync"/> does for one world),
        /// starts the main world, which must succeed, then each extra world, which may fail and is retried.</summary>
        public async Task StartAsync()
        {
            lock (_gate) { if (_started || _disposed) throw new InvalidOperationException("Local worlds are started or disposed."); _started = true; }
            if (DmeProgram.LocalGameplay != null || DmeProgram.TcpServer.IsRunning || DmeProgram.Managers.ContainsKey(_applicationId))
                throw new IOException("Integrated DME ownership is already assigned.");
            try
            {
                DmeProgram.SERVER_IP = _address;
                DmeProgram.RetailGameplayProtocol = _protocol ?? 1740;
                DmeProgram.Settings.TCPPort = 10073;
                _portBudget.ApplyTo(DmeProgram.Settings);
                Logger.Info($"DME UDP port capacity: {_portBudget.Describe()}");
                DmeProgram.Plugins = Program.Plugins ?? new Server.Plugins.PluginsManager("plugins/");
                _manager = new Server.Dme.MediusManager(_applicationId) { LocalOnly = true };
                DmeProgram.Managers.Add(_applicationId, _manager);
                await Main.StartSharedAsync(_manager);
                foreach (var extra in _extras) await StartExtraAsync(extra);
                DmeProgram.LocalGameplay = this;
                await DmeProgram.TcpServer.StartAsync();
                lock (_gate) _transportStarted = true;
            }
            catch { await DisposeAsync(); throw; }
        }

        async Task StartExtraAsync(ExtraWorld extra)
        {
            var spec = extra.Spec;
            LocalDmeHost host;
            try { host = spec.Create(); }
            catch (Exception error) when (error is ArgumentException || error is InvalidDataException)
            {
                Logger.Error($"Extra local world misconfigured: world={spec.Name} game_type={spec.GameType} error={error.GetType().Name} reason=\"{error.Message}\"");
                lock (_gate) extra.NextAttempt = DateTime.MaxValue;
                return;
            }
            // These worlds have no worker ID; without a name each would count as the main world.
            host.MetricsWorld = spec.Name;
            try
            {
                await host.StartSharedAsync(_manager);
                bool keep;
                lock (_gate) { keep = !_disposed; if (keep) extra.Host = host; }
                if (keep) Logger.Info($"Extra local world started: world={spec.Name} game_type={spec.GameType} world_id={host.World?.WorldId}");
                else await host.DisposeAsync();
            }
            catch (Exception error) when (error is IOException || error is ArgumentException || error is InvalidOperationException || error is TimeoutException)
            {
                // StartSharedAsync disposed the host; a fresh one is created on the next attempt.
                lock (_gate) extra.NextAttempt = DateTime.UtcNow + RetryInterval;
                Logger.Warn($"Extra local world unavailable: world={spec.Name} game_type={spec.GameType} error={error.GetType().Name} reason=\"{error.Message}\"; joins for it are refused, retrying in {RetryInterval.TotalSeconds:0} s");
            }
        }

        void RetryExtras()
        {
            lock (_gate)
            {
                if (_disposed) return;
                foreach (var extra in _extras)
                {
                    if (extra.Host != null || !extra.Start.IsCompleted || DateTime.UtcNow < extra.NextAttempt) continue;
                    extra.NextAttempt = DateTime.MaxValue;
                    extra.Start = StartExtraAsync(extra);
                }
            }
        }

        /// <summary>The registry's tick shape: transport input, each world, transport output, world output.</summary>
        public async Task TickAsync()
        {
            PruneJoinIntents();
            bool transport;
            lock (_gate) { if (_disposed || !_started) return; transport = _transportStarted; }
            RetryExtras();
            var extras = StartedExtras();
            if (transport) await DmeProgram.TcpServer.HandleIncomingMessages();
            await Main.TickWorldAsync(flushOutput: false);
            foreach (var (_, extra) in extras) await extra.TickWorldAsync(flushOutput: false);
            if (transport) await DmeProgram.TcpServer.HandleOutgoingMessages();
            Main.FlushWorldOutput();
            foreach (var (_, extra) in extras) extra.FlushWorldOutput();
        }

        /// <summary>Whether a lobby game type goes to an extra world.</summary>
        public bool ServesExtra(uint gameType) => _extras.Any(extra => (uint)extra.Spec.GameType == gameType);
        // Only a mode join (kind 1) names a game type. Any other kind (a 2.12 join by location, kind 2)
        // goes to the main world, which refuses it as preference_unsupported (result 2) and logs its value.
        bool ForExtra(MagJoinGameRequest request) => request.Preference == 1 && ServesExtra(request.Value);

        // ---- Lobby ----
        public bool UsesFactionMatchmaking => true;
        public bool SupportsLoadoutLayoutChanges =>
            Main.SupportsLoadoutLayoutChanges && StartedExtras().All(extra => !extra.Host.IsReady || extra.Host.SupportsLoadoutLayoutChanges);

        public void QueueJoin(MagMlsSession session, MagJoinGameRequest request, Action<MagPluginClientMessage> send,
            Func<bool> connected, Action<MagCharacterRecord> notify = null)
        {
            if (LocalDmeHost.JoinSessionRejection(session) != null)
            { send(Refusal(request.TransactionId)); return; }
            var intent = new JoinIntent { Session = session, Request = request, Account = session.AuthenticatedAccount,
                Character = session.CharacterId, Connected = connected };
            lock (_gate)
            {
                if (_disposed) { send(Refusal(request.TransactionId, MagJoinResult212.QueueDisabled)); return; }
                // TryBind uses this same gate. A claim and a replacement have
                // one winner; the claimed check cannot precede an intervening bind.
                if (Main.HasClaimedAdmission(intent.Account) ||
                    StartedExtras().Any(extra => extra.Host.HasClaimedAdmission(intent.Account)))
                // Already in a match: "not now" in the lobby's numbers, but no game is full.
                { var busy = Refusal(request.TransactionId); busy.Result = 6; send(busy); return; }
                if (_joinIntents.TryGetValue(intent.Account, out var previous))
                {
                    Interlocked.Exchange(ref previous.Current, 0);
                    CancelIntent(previous);
                }
                _joinIntents[intent.Account] = intent;
            }
            bool Current() => Volatile.Read(ref intent.Current) != 0 && intent.Alive;
            void Send(MagPluginClientMessage message)
            {
                if (!Current()) return;
                // Host callbacks may hold their own gate. Mark completion
                // without taking the wrapper gate; its tick removes the entry.
                if (message is MagJoinGameResponse { Result: not 0 }) Interlocked.Exchange(ref intent.Completed, 1);
                send(message);
            }
            if (ForExtra(request))
            {
                var extra = ExtraFor((int)request.Value);
                if (extra == null)
                {
                    Logger.Warn($"Gameplay join rejected: reason=extra_world_unavailable world={ExtraWorldMode.NameOf((int)request.Value)} game_type={request.Value} preference={request.Preference}");
                    Send(Refusal(request.TransactionId, MagJoinResult212.QueueDisabled));
                    return;
                }
                extra.QueueJoin(session, request, Send, Current, notify);
                return;
            }
            if (Main.UsesFactionMatchmaking) { Main.QueueJoin(session, request, Send, Current, notify); return; }
            _ = DirectJoinAsync(session, request, Send, Current, notify);
        }

        // The main world's direct join, answered through the queue's send as MLS answers it.
        async Task DirectJoinAsync(MagMlsSession session, MagJoinGameRequest request, Action<MagPluginClientMessage> send,
            Func<bool> connected, Action<MagCharacterRecord> notify)
        {
            MagJoinGameResponse reply;
            try { reply = await Main.JoinAsync(session, request, notify, connected, requeueOnFailure: false); }
            catch (Exception error) when (error is IOException || error is InvalidOperationException || error is ObjectDisposedException)
            {
                Logger.Warn($"Gameplay join failed: world=main error={error.GetType().Name}");
                reply = Refusal(request.TransactionId);
            }
            if (connected()) send(reply);
            else Main.CancelQueuedJoin(session, request);
        }

        MagJoinGameResponse Refusal(int transactionId, MagJoinResult212 result212 = MagJoinResult212.Failed)
        {
            MagJoinGameResponse response = _applicationId == 20231 ? new MagRetailJoinGameResponse() : new MagJoinGameResponse();
            response.TransactionId = transactionId; response.Result = 2; response.Result212 = result212;
            return response;
        }

        public Task<MagJoinGameResponse> JoinAsync(MagMlsSession session, MagJoinGameRequest request, Action<MagCharacterRecord> notify = null)
        {
            if (!ForExtra(request)) return Main.JoinAsync(session, request, notify);
            var extra = ExtraFor((int)request.Value);
            return extra != null ? extra.JoinAsync(session, request, notify) : Task.FromResult(Refusal(request.TransactionId, MagJoinResult212.QueueDisabled));
        }

        void PruneJoinIntents()
        {
            lock (_gate)
            {
                if (_disposed) return;
                foreach (var intent in _joinIntents.Values.Where(intent =>
                    Volatile.Read(ref intent.Completed) != 0 || !intent.Alive).ToArray())
                {
                    Interlocked.Exchange(ref intent.Current, 0);
                    _joinIntents.Remove(intent.Account);
                    CancelIntent(intent);
                }
            }
        }

        void CancelIntent(JoinIntent intent)
        {
            Main.CancelQueuedJoin(intent.Session, intent.Request);
            foreach (var (_, extra) in StartedExtras()) extra.CancelQueuedJoin(intent.Session, intent.Request);
        }

        public void CancelQueuedJoin(MagMlsSession session)
        {
            if (session == null) return;
            JoinIntent intent = null;
            lock (_gate)
            {
                if (session.AuthenticatedAccount != null &&
                    _joinIntents.TryGetValue(session.AuthenticatedAccount, out var current) &&
                    ReferenceEquals(current.Session, session))
                {
                    intent = current;
                    Interlocked.Exchange(ref intent.Current, 0);
                    _joinIntents.Remove(session.AuthenticatedAccount);
                }
            }
            if (intent != null) CancelIntent(intent);
        }

        public void ArmoryLoadoutCommitted(string account, uint character)
        {
            Main.ArmoryLoadoutCommitted(account, character);
            foreach (var (_, extra) in StartedExtras()) extra.ArmoryLoadoutCommitted(account, character);
        }

        /// <summary>The offer of the world serving the mode. An extra world that has not started, or whose worker
        /// brought no match profiles, is unavailable rather than unserved.</summary>
        public MagModeOffer Offer(int gameType, byte faction) =>
            !ServesExtra((uint)gameType) ? Main.Offer(gameType, faction) :
            ExtraFor(gameType) is { UsesFactionMatchmaking: true } extra ? extra.Offer(gameType, faction) : new MagModeOffer(MagModeAvailability.Unavailable);
        public byte? SavedFaction(MagMlsSession session) => Main.SavedFaction(session);

        /// <summary>The main world's status with each started extra world's rows for its mode added.</summary>
        public MagServerStatusResponse Status(int transactionId)
        {
            var status = Main.Status(transactionId);
            foreach (var (spec, extra) in StartedExtras()) status = Merge(status, extra.Status(transactionId), spec.GameType);
            return status;
        }

        /// <summary>Adds an extra world's rows for its mode to the main status. An Escalation world's arrays carry
        /// a fifth (internal) game type row; the merged arrays grow to hold it. Only the 2.12 translation reads
        /// that row (<see cref="Mag212LobbyTranslation"/>), and only a 2.12 server has an Escalation world.</summary>
        public static MagServerStatusResponse Merge(MagServerStatusResponse main, MagServerStatusResponse extra, int extraGameType)
        {
            if (extra == null) return main;
            if (extra.PlayersInGame.Length > main.PlayersInGame.Length)
            {
                var players = main.PlayersInGame; var queues = main.QueueSizes; var enabled = main.QueueEnabled; var minimum = main.MinimumPlayers;
                Array.Resize(ref players, extra.PlayersInGame.Length); Array.Resize(ref queues, extra.QueueSizes.Length);
                Array.Resize(ref enabled, extra.QueueEnabled.Length); Array.Resize(ref minimum, Math.Max(minimum.Length, extra.MinimumPlayers.Length));
                main.PlayersInGame = players; main.QueueSizes = queues; main.QueueEnabled = enabled; main.MinimumPlayers = minimum;
            }
            for (int i = 0; i < main.PlayersInGame.Length && i < extra.PlayersInGame.Length; i++)
            {
                main.PlayersInGame[i] += extra.PlayersInGame[i];
                main.QueueSizes[i] += extra.QueueSizes[i];
                main.QueueEnabled[i] |= extra.QueueEnabled[i];
            }
            if (extraGameType < main.MinimumPlayers.Length && extraGameType < extra.MinimumPlayers.Length)
                main.MinimumPlayers[extraGameType] = extra.MinimumPlayers[extraGameType];
            return main;
        }

        // ---- DME sink: the world the client joined owns it ----
        LocalDmeHost Owner(DmeClient client)
        {
            var world = client?.DmeWorld;
            if (world == null) return null;
            if (Main.World is { Destroyed: false } main && main.WorldId == world.WorldId) return Main;
            foreach (var (_, extra) in StartedExtras())
                if (extra.World is { Destroyed: false } other && other.WorldId == world.WorldId) return extra;
            return null;
        }
        public bool TryBind(DmeClient client, RT_MSG_CLIENT_CONNECT_TCP_AUX_UDP connect)
        {
            lock (_gate)
            {
                if (_disposed || client == null) return false;
                var intent = _joinIntents.Values.FirstOrDefault(intent =>
                    Volatile.Read(ref intent.Current) != 0 && intent.Alive && intent.Session.SessionKey == client.SessionKey);
                if (intent == null || Owner(client)?.TryBind(client, connect) != true) return false;
                // Claimed ownership now lives in the host reservation; no MLS
                // session/request reference is needed in the intent dictionary.
                Interlocked.Exchange(ref intent.Current, 0);
                _joinIntents.Remove(intent.Account);
                return true;
            }
        }
        public bool CanUse(DmeClient client) => Owner(client)?.CanUse(client) == true;
        public void Connected(DmeClient client) => Owner(client)?.Connected(client);
        public void Event(DmeClient client, string transport, byte rtType, byte? pluginId, byte[] payload) =>
            Owner(client)?.Event(client, transport, rtType, pluginId, payload);
        public void Voice(DmeClient client, string transport, byte rtType, byte[] body) =>
            Owner(client)?.Voice(client, transport, rtType, body);
        public bool EndMovedSession(DmeClient client) => Owner(client)?.EndMovedSession(client) == true;

        /// <summary>Every started world for the operator kill and status (docs/admin-cli.md): the main
        /// world as <c>gameplay</c>, each extra world by its mode name.</summary>
        public IReadOnlyList<MagAdminGameplayHost> AdminGameplayHosts()
        {
            var hosts = new List<MagAdminGameplayHost> { new("gameplay", Main) };
            foreach (var (spec, extra) in StartedExtras()) hosts.Add(new MagAdminGameplayHost(spec.Name, extra));
            return hosts;
        }

        /// <summary>Every started world's status, under its admin name.</summary>
        public IReadOnlyList<MagWorldStatus> StatusWorlds(int? portCapacity) => AdminGameplayHosts()
            .Select(host => MagServerStatus.Describe(host.WorkerId, false, host.Host.GetPlacement(), portCapacity)).ToArray();

        public async ValueTask DisposeAsync()
        {
            Task[] pending;
            LocalDmeHost[] extras;
            bool transport;
            lock (_gate)
            {
                if (_disposed) return;
                _disposed = true; transport = _transportStarted;
                foreach (var intent in _joinIntents.Values) Interlocked.Exchange(ref intent.Current, 0);
                _joinIntents.Clear();
                pending = _extras.Select(extra => extra.Start).ToArray();
                extras = _extras.Where(extra => extra.Host != null).Select(extra => extra.Host).ToArray();
                foreach (var extra in _extras) extra.Host = null;
            }
            try { await Task.WhenAll(pending).WaitAsync(TimeSpan.FromSeconds(10)); }
            catch (TimeoutException) { Logger.Error("Extra local world start did not finish before disposal."); }
            foreach (var extra in extras) await extra.DisposeAsync();
            await Main.DisposeAsync();
            if (_manager != null) DmeProgram.Managers.Remove(_applicationId);
            if (transport) await DmeProgram.TcpServer.Stop();
            if (DmeProgram.LocalGameplay == this) DmeProgram.LocalGameplay = null;
        }
    }

    /// <summary>
    /// A mode that may have its own extra 2.12 local world, and the environment that configures it:
    /// <c>{Prefix}_GAMEPLAY_HOST</c> (required to enable it), <c>{Prefix}_GAMEPLAY_PORT</c>,
    /// <c>{Prefix}_MINIMUM_PLAYERS</c>, <c>{Prefix}_MAXIMUM_PLAYERS</c> (humans) and
    /// <c>{Prefix}_WORLD_CAPACITY</c> (Characters).
    /// </summary>
    /// <param name="GameType">The v1.0 lobby game type the world serves.</param>
    /// <param name="DefaultMinimumPlayers">Humans a match needs when <c>_MINIMUM_PLAYERS</c> is unset;
    /// also the lowest value it accepts and the lowest <c>_MAXIMUM_PLAYERS</c>.</param>
    /// <param name="MinimumPlayersPerTeam">Humans each side needs to form a match: per role (attacking, defending)
    /// for a two-faction mode, per faction (Valor, Raven, S.V.E.R.) for Escalation, whose
    /// <c>{Prefix}_MINIMUM_PER_FACTION</c> may set them.</param>
    public sealed record ExtraWorldMode(string Name, string Prefix, int GameType, int DefaultMinimumPlayers, int[] MinimumPlayersPerTeam)
    {
        /// <summary>Domination (2.12 mask <c>0x10</c>, v1.0 type 2): two humans by default, one per side.</summary>
        public static readonly ExtraWorldMode Domination = new("domination", "MAG_V212_DOMINATION", 2, 2, new[] { 1, 1 });
        /// <summary>Acquisition (2.12 mask <c>0x04</c>, v1.0 type 1): one human may start a match alone;
        /// the worker's bot-filled profiles fill both sides.</summary>
        public static readonly ExtraWorldMode Acquisition = new("acquisition", "MAG_V212_ACQUISITION", 1, 1, new[] { 0, 0 });
        /// <summary>Escalation (2.12 mask <c>0x02</c>, internal type 4; no v1.0 type): three factions, one human
        /// may start a match by default and no faction needs one; the worker's bot-filled profiles fill all three.</summary>
        public static readonly ExtraWorldMode Escalation = new("escalation", "MAG_V212_ESCALATION", MagMatchProfile.EscalationGameType, 1, new[] { 0, 0, 0 });
        /// <summary>Interdiction (2.12 mask 0x08, internal type 5): two factions with a 128-Character world.</summary>
        public static readonly ExtraWorldMode Interdiction = new("interdiction", "MAG_V212_INTERDICTION", MagMatchProfile.InterdictionGameType, 1, new[] { 0, 0 });
        /// <summary>Every mode that may have an extra world, in startup order.</summary>
        public static readonly IReadOnlyList<ExtraWorldMode> All = Array.AsReadOnly(new[] { Domination, Acquisition, Escalation, Interdiction });

        /// <summary>A three-faction mode (Escalation): its minima are per faction.</summary>
        public bool ThreeFactions => MinimumPlayersPerTeam.Length == 3;

        public string HostVariable => Prefix + "_GAMEPLAY_HOST";
        public string PortVariable => Prefix + "_GAMEPLAY_PORT";
        public string MinimumPlayersVariable => Prefix + "_MINIMUM_PLAYERS";
        public string MaximumPlayersVariable => Prefix + "_MAXIMUM_PLAYERS";
        public string WorldCapacityVariable => Prefix + "_WORLD_CAPACITY";
        /// <summary>Humans each faction needs, "Valor,Raven,S.V.E.R." (three-faction modes only).</summary>
        public string MinimumPerFactionVariable => Prefix + "_MINIMUM_PER_FACTION";

        /// <summary>The admin name of the extra world serving a v1.0 game type.</summary>
        public static string NameOf(int gameType) => All.FirstOrDefault(mode => mode.GameType == gameType)?.Name ?? "extra";
    }

    /// <summary>
    /// An optional extra local world, from the environment. Only the opt-in 2.12 local gameplay
    /// (<c>MAG_V212_LOCAL_GAMEPLAY=1</c>, application 20231, protocol 1793) may name one, and only for a
    /// mode in <see cref="ExtraWorldMode.All"/>, each with its own variables:
    /// <list type="bullet">
    /// <item>Domination: <c>MAG_V212_DOMINATION_GAMEPLAY_HOST</c> (required to enable it),
    /// <c>MAG_V212_DOMINATION_GAMEPLAY_PORT</c> (default 31000), <c>MAG_V212_DOMINATION_MINIMUM_PLAYERS</c>
    /// (default 2), <c>MAG_V212_DOMINATION_MAXIMUM_PLAYERS</c> (humans, default 32) and
    /// <c>MAG_V212_DOMINATION_WORLD_CAPACITY</c> (Characters, default 256). Each side needs one human by default. With
    /// <c>MAG_V212_DOMINATION_DEVELOPMENT_SOLO_BOT_FILL=1</c>, bot-filled profiles can start with one human total.</item>
    /// <item>Acquisition: <c>MAG_V212_ACQUISITION_GAMEPLAY_HOST</c> (required to enable it),
    /// <c>MAG_V212_ACQUISITION_GAMEPLAY_PORT</c> (default 31000), <c>MAG_V212_ACQUISITION_MINIMUM_PLAYERS</c>
    /// (default 1), <c>MAG_V212_ACQUISITION_MAXIMUM_PLAYERS</c> (humans, default 32) and
    /// <c>MAG_V212_ACQUISITION_WORLD_CAPACITY</c> (Characters, default 256). No side needs a human.</item>
    /// <item>Escalation: <c>MAG_V212_ESCALATION_GAMEPLAY_HOST</c> (required to enable it),
    /// <c>MAG_V212_ESCALATION_GAMEPLAY_PORT</c> (default 31000), <c>MAG_V212_ESCALATION_MINIMUM_PLAYERS</c>
    /// (default 1), <c>MAG_V212_ESCALATION_MINIMUM_PER_FACTION</c> (humans per faction as "Valor,Raven,S.V.E.R.",
    /// default 0,0,0), <c>MAG_V212_ESCALATION_MAXIMUM_PLAYERS</c> (humans, default 32) and
    /// <c>MAG_V212_ESCALATION_WORLD_CAPACITY</c> (Characters, default 256). Its worker serves only three-faction
    /// profiles. Unset, an Escalation join (mask 0x02) goes to the main world, which refuses it (mode_not_current).</item>
    /// <item>Interdiction: <c>MAG_V212_INTERDICTION_GAMEPLAY_HOST</c> enables a two-faction world;
    /// the same _GAMEPLAY_PORT (31000), _MINIMUM_PLAYERS (1), _MAXIMUM_PLAYERS (32) and
    /// _WORLD_CAPACITY (128, at most 128) suffixes apply. No side needs a human when bot fill is supported.</item>
    /// </list>
    /// The worker advertises its match profiles; it may serve only some faction pairs.
    /// </summary>
    /// <param name="MinimumPerFaction">Escalation's humans per faction (Valor, Raven, S.V.E.R.); null keeps the
    /// mode's default minima.</param>
    public sealed record ExtraWorldSettings(ExtraWorldMode Mode, string Host, int Port, int MinimumPlayers, int MaximumPlayers, int WorldCapacity,
        IReadOnlyList<int> MinimumPerFaction = null)
    {
        public const string DominationSoloVariable = "MAG_V212_DOMINATION_DEVELOPMENT_SOLO_BOT_FILL";
        bool DevelopmentSoloBotFill { get; init; }
        /// <summary>The Domination world's host variable (the original extra world).</summary>
        public static string HostVariable => ExtraWorldMode.Domination.HostVariable;

        /// <summary>Whether <see cref="DominationSoloVariable"/> asks for solo bot fill: <c>1</c> does; unset,
        /// empty and <c>0</c> are off. Any other value throws.</summary>
        public static bool DominationSoloRequested(Func<string, string> read) => read(DominationSoloVariable) switch
        {
            null or "" or "0" => false,
            "1" => true,
            _ => throw new InvalidDataException(DominationSoloVariable + " must be 0 or 1."),
        };

        /// <summary>The process-wide startup check: an invalid value, or <c>1</c> without MAG_LOCAL_DME=1 or with a
        /// MAG_WORLD_REGISTRY, throws. Unset, empty and <c>0</c> never refuse startup.</summary>
        public static void CheckDominationSoloStartup(Func<string, string> read)
        {
            if (DominationSoloRequested(read) && (read("MAG_LOCAL_DME") != "1" || read("MAG_WORLD_REGISTRY") != null))
                throw new InvalidDataException(DominationSoloVariable + " requires MAG_LOCAL_DME=1 and no MAG_WORLD_REGISTRY.");
        }

        public int GameType => Mode.GameType;

        /// <summary>Every configured extra world, in <see cref="ExtraWorldMode.All"/> order; empty when none
        /// is. Invalid or unqualified settings throw.</summary>
        public static IReadOnlyList<ExtraWorldSettings> FromEnvironment(Func<string, string> read, int applicationId, uint protocol) =>
            ExtraWorldMode.All.Select(mode => FromEnvironment(mode, read, applicationId, protocol)).Where(settings => settings != null).ToArray();

        /// <summary>Null when no extra world is configured for <paramref name="mode"/>. Invalid or
        /// unqualified settings throw.</summary>
        public static ExtraWorldSettings FromEnvironment(ExtraWorldMode mode, Func<string, string> read, int applicationId, uint protocol)
        {
            ArgumentNullException.ThrowIfNull(mode);
            string hostVariable = mode.HostVariable;
            string host = read(hostVariable);
            bool solo = mode == ExtraWorldMode.Domination && DominationSoloRequested(read);
            if (string.IsNullOrEmpty(host))
            {
                foreach (var name in Variables(mode))
                    if (!string.IsNullOrEmpty(read(name))) throw new InvalidDataException(name + " requires " + hostVariable + ".");
                if (solo) throw new InvalidDataException(DominationSoloVariable + " requires " + hostVariable + ".");
                return null;
            }
            if (applicationId != 20231 || protocol != 1793 || read(MagRetail212CharacterProfile.LocalGameplayVariable) != "1" ||
                read("MAG_LOCAL_DME") != "1" || !string.IsNullOrEmpty(read("MAG_WORLD_REGISTRY")))
                throw new InvalidDataException(hostVariable + " requires application 20231, protocol 1793, MAG_LOCAL_DME=1, " +
                    MagRetail212CharacterProfile.LocalGameplayVariable + "=1 and no MAG_WORLD_REGISTRY.");
            if (host.Length > 253 || host.Any(c => !(char.IsAsciiLetterOrDigit(c) || c == '.' || c == '-')))
                throw new InvalidDataException(hostVariable + " must be a host name.");
            int Number(string name, int fallback, int min, int max)
            {
                string value = read(name);
                if (string.IsNullOrEmpty(value)) return fallback;
                if (!int.TryParse(value, System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out int number) ||
                    number < min || number > max)
                    throw new InvalidDataException($"{name} must be {min}..{max}.");
                return number;
            }
            int floor = solo ? 1 : mode.DefaultMinimumPlayers;
            int port = Number(mode.PortVariable, 31000, 1, 65535);
            int maximum = Number(mode.MaximumPlayersVariable, 32, mode.DefaultMinimumPlayers, MagWorldCapacity.LegacyWorldCharacters);
            int minimum = Number(mode.MinimumPlayersVariable, floor, floor, maximum);
            int worldMaximum = mode.GameType == MagMatchProfile.InterdictionGameType ? 128 : MagWorldCapacity.MaximumWorldCharacters;
            int capacity = Number(mode.WorldCapacityVariable, worldMaximum, maximum, worldMaximum);
            IReadOnlyList<int> perFaction = null;
            string factions = mode.ThreeFactions ? read(mode.MinimumPerFactionVariable) : null;
            if (!string.IsNullOrEmpty(factions))
            {
                // Three counts (Valor, Raven, S.V.E.R.), each 0..maximum, together at most the maximum.
                var counts = new List<int>();
                foreach (var part in factions.Split(','))
                    counts.Add(int.TryParse(part, System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out int count) &&
                        count <= maximum ? count : -1);
                if (counts.Count != 3 || counts.Any(count => count < 0) || counts.Sum() > maximum)
                    throw new InvalidDataException($"{mode.MinimumPerFactionVariable} must be three counts (Valor,Raven,S.V.E.R.) totalling at most {maximum}.");
                perFaction = counts.AsReadOnly();
            }
            return new ExtraWorldSettings(mode, host, port, minimum, maximum, capacity, perFaction) { DevelopmentSoloBotFill = solo };
        }

        // Every variable of a mode besides its host.
        static IEnumerable<string> Variables(ExtraWorldMode mode)
        {
            yield return mode.PortVariable; yield return mode.MinimumPlayersVariable;
            yield return mode.MaximumPlayersVariable; yield return mode.WorldCapacityVariable;
            if (mode.ThreeFactions) yield return mode.MinimumPerFactionVariable;
        }

        /// <summary>The minima the world's host takes: per faction for Escalation, else per side.</summary>
        public int[] MinimumPlayersPerTeam => DevelopmentSoloBotFill ? new[] { 0, 0 } :
            MinimumPerFaction?.ToArray() ?? (int[])Mode.MinimumPlayersPerTeam.Clone();

        public LocalDmeHostOptions Options(IPAddress address, ushort gameTcpPort) =>
            new(20231, Mode.GameType, MinimumPlayers, MaximumPlayers, MinimumPlayersPerTeam, new[] { 0, 1, 2 }, address, gameTcpPort,
                worldCapacity: WorldCapacity)
            { GameplayProtocol = 1793, PartialFactionPairs = true };
    }
}
