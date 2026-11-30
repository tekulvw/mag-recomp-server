using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Threading.Tasks;
using DotNetty.Common.Internal.Logging;
using RT.Models;
using RT.Models.MAG;
using DmeClient = Server.Dme.Models.ClientObject;
using DmeProgram = Server.Dme.Program;

namespace Server.Medius
{
    /// <summary>
    /// Two local gameplay worlds on one integrated DME, chosen by game type: the main world (the one
    /// <c>MAG_LOCAL_DME</c> always served) and one more world for another mode, each with its own
    /// gameplay worker. A queue join goes to the world serving its requested mode; the main world keeps
    /// its own admission (a direct join, or its faction matchmaking). DME clients reach the world whose
    /// DME world they joined. Built only when an extra world is configured (see
    /// <see cref="ExtraWorldSettings"/>); without one Medius runs the single <see cref="LocalDmeHost"/>
    /// exactly as before.
    /// </summary>
    /// <remarks>The extra world is optional at runtime: when its worker cannot be reached the main world
    /// still starts, joins for the extra mode are refused with the ordinary no-world result (2) and
    /// logged, and the extra world is started again every <see cref="RetryInterval"/>.</remarks>
    public sealed class MagLocalGameplayWorlds : IMagGameplayLobby, Server.Dme.ILocalGameplaySink, IAsyncDisposable
    {
        static readonly IInternalLogger Logger = InternalLoggerFactory.GetInstance<MagLocalGameplayWorlds>();
        public static readonly TimeSpan RetryInterval = TimeSpan.FromSeconds(10);
        readonly object _gate = new();
        readonly Func<LocalDmeHost> _createExtra;
        readonly IPAddress _address;
        readonly uint? _protocol;
        readonly MagDmePortBudget _portBudget;
        readonly int _applicationId;
        Server.Dme.MediusManager _manager;
        LocalDmeHost _extra;
        Task _extraStart = Task.CompletedTask;
        DateTime _nextExtraAttempt = DateTime.MinValue;
        bool _started, _disposed, _transportStarted;

        /// <summary>The world every mode except <see cref="ExtraGameType"/> uses.</summary>
        public LocalDmeHost Main { get; }
        /// <summary>The v1.0 lobby game type the extra world serves.</summary>
        public int ExtraGameType { get; }
        /// <summary>The extra world while it is started, else null.</summary>
        public LocalDmeHost Extra { get { lock (_gate) return _extra; } }

        public MagLocalGameplayWorlds(LocalDmeHost main, int extraGameType, Func<LocalDmeHost> createExtra,
            int applicationId, IPAddress advertisedAddress, uint? gameplayProtocol, MagDmePortBudget portBudget)
        {
            Main = main ?? throw new ArgumentNullException(nameof(main));
            _createExtra = createExtra ?? throw new ArgumentNullException(nameof(createExtra));
            if (extraGameType < 0 || extraGameType > 3) throw new ArgumentOutOfRangeException(nameof(extraGameType));
            ExtraGameType = extraGameType;
            _applicationId = applicationId;
            _address = advertisedAddress ?? throw new ArgumentNullException(nameof(advertisedAddress));
            _protocol = gameplayProtocol;
            _portBudget = portBudget ?? MagDmePortBudget.Unbounded();
        }

        /// <summary>Owns the integrated DME (as <see cref="LocalDmeHost.StartAsync"/> does for one world),
        /// starts the main world, which must succeed, then the extra world, which may fail and is retried.</summary>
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
                DmeProgram.Settings.UDPPort = MagDmePortBudget.FirstPort;
                DmeProgram.Settings.UDPPortLast = _portBudget.LastPort ?? 0;
                Logger.Info($"DME UDP port capacity: {_portBudget.Describe()}");
                DmeProgram.Plugins = Program.Plugins ?? new Server.Plugins.PluginsManager("plugins/");
                _manager = new Server.Dme.MediusManager(_applicationId) { LocalOnly = true };
                DmeProgram.Managers.Add(_applicationId, _manager);
                await Main.StartSharedAsync(_manager);
                await StartExtraAsync();
                DmeProgram.LocalGameplay = this;
                await DmeProgram.TcpServer.StartAsync();
                lock (_gate) _transportStarted = true;
            }
            catch { await DisposeAsync(); throw; }
        }

        async Task StartExtraAsync()
        {
            LocalDmeHost host;
            try { host = _createExtra(); }
            catch (Exception error) when (error is ArgumentException || error is InvalidDataException)
            {
                Logger.Error($"Extra local world misconfigured: game_type={ExtraGameType} error={error.GetType().Name} reason=\"{error.Message}\"");
                lock (_gate) _nextExtraAttempt = DateTime.MaxValue;
                return;
            }
            try
            {
                await host.StartSharedAsync(_manager);
                bool keep;
                lock (_gate) { keep = !_disposed; if (keep) _extra = host; }
                if (keep) Logger.Info($"Extra local world started: game_type={ExtraGameType} world={host.World?.WorldId}");
                else await host.DisposeAsync();
            }
            catch (Exception error) when (error is IOException || error is ArgumentException || error is InvalidOperationException || error is TimeoutException)
            {
                // StartSharedAsync disposed the host; a fresh one is created on the next attempt.
                lock (_gate) _nextExtraAttempt = DateTime.UtcNow + RetryInterval;
                Logger.Warn($"Extra local world unavailable: game_type={ExtraGameType} error={error.GetType().Name} reason=\"{error.Message}\"; joins for it are refused, retrying in {RetryInterval.TotalSeconds:0} s");
            }
        }

        void RetryExtra()
        {
            lock (_gate)
            {
                if (_disposed || _extra != null || !_extraStart.IsCompleted || DateTime.UtcNow < _nextExtraAttempt) return;
                _nextExtraAttempt = DateTime.MaxValue;
                _extraStart = StartExtraAsync();
            }
        }

        /// <summary>The registry's tick shape: transport input, each world, transport output, world output.</summary>
        public async Task TickAsync()
        {
            bool transport;
            lock (_gate) { if (_disposed || !_started) return; transport = _transportStarted; }
            RetryExtra();
            var extra = Extra;
            if (transport) await DmeProgram.TcpServer.HandleIncomingMessages();
            await Main.TickWorldAsync(flushOutput: false);
            if (extra != null) await extra.TickWorldAsync(flushOutput: false);
            if (transport) await DmeProgram.TcpServer.HandleOutgoingMessages();
            Main.FlushWorldOutput();
            extra?.FlushWorldOutput();
        }

        /// <summary>Whether a v1.0 lobby game type goes to the extra world.</summary>
        public bool ServesExtra(uint gameType) => gameType == (uint)ExtraGameType;

        // ---- Lobby ----
        public bool UsesFactionMatchmaking => true;
        public bool SupportsLoadoutLayoutChanges
        {
            get { var extra = Extra; return Main.SupportsLoadoutLayoutChanges && (extra == null || !extra.IsReady || extra.SupportsLoadoutLayoutChanges); }
        }

        public void QueueJoin(MagMlsSession session, MagJoinGameRequest request, Action<MagPluginClientMessage> send,
            Func<bool> connected, Action<MagCharacterRecord> notify = null)
        {
            if (ServesExtra(request.Value))
            {
                var extra = Extra;
                if (extra == null)
                {
                    Logger.Warn($"Gameplay join rejected: reason=extra_world_unavailable game_type={request.Value} preference={request.Preference}");
                    send(Refusal(request.TransactionId));
                    return;
                }
                extra.QueueJoin(session, request, send, connected, notify);
                return;
            }
            if (Main.UsesFactionMatchmaking) { Main.QueueJoin(session, request, send, connected, notify); return; }
            _ = DirectJoinAsync(session, request, send, connected, notify);
        }

        // The main world's direct join, answered through the queue's send as MLS answers it.
        async Task DirectJoinAsync(MagMlsSession session, MagJoinGameRequest request, Action<MagPluginClientMessage> send,
            Func<bool> connected, Action<MagCharacterRecord> notify)
        {
            MagJoinGameResponse reply;
            try { reply = await Main.JoinAsync(session, request, notify); }
            catch (Exception error) when (error is IOException || error is InvalidOperationException || error is ObjectDisposedException)
            {
                Logger.Warn($"Gameplay join failed: world=main error={error.GetType().Name}");
                reply = Refusal(request.TransactionId);
            }
            if (connected()) send(reply);
        }

        MagJoinGameResponse Refusal(int transactionId)
        {
            MagJoinGameResponse response = _applicationId == 20231 ? new MagRetailJoinGameResponse() : new MagJoinGameResponse();
            response.TransactionId = transactionId; response.Result = 2;
            return response;
        }

        public Task<MagJoinGameResponse> JoinAsync(MagMlsSession session, MagJoinGameRequest request, Action<MagCharacterRecord> notify = null)
        {
            if (!ServesExtra(request.Value)) return Main.JoinAsync(session, request, notify);
            var extra = Extra;
            return extra != null ? extra.JoinAsync(session, request, notify) : Task.FromResult(Refusal(request.TransactionId));
        }

        public void CancelQueuedJoin(MagMlsSession session)
        {
            Main.CancelQueuedJoin(session);
            Extra?.CancelQueuedJoin(session);
        }

        public void ArmoryLoadoutCommitted(string account, uint character)
        {
            Main.ArmoryLoadoutCommitted(account, character);
            Extra?.ArmoryLoadoutCommitted(account, character);
        }

        /// <summary>The main world's status with the extra world's rows for its mode added.</summary>
        public MagServerStatusResponse Status(int transactionId) => Merge(Main.Status(transactionId), Extra?.Status(transactionId), ExtraGameType);

        public static MagServerStatusResponse Merge(MagServerStatusResponse main, MagServerStatusResponse extra, int extraGameType)
        {
            if (extra == null) return main;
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
            var extra = Extra;
            return extra?.World is { Destroyed: false } other && other.WorldId == world.WorldId ? extra : null;
        }
        public bool TryBind(DmeClient client, RT_MSG_CLIENT_CONNECT_TCP_AUX_UDP connect) => Owner(client)?.TryBind(client, connect) == true;
        public bool CanUse(DmeClient client) => Owner(client)?.CanUse(client) == true;
        public void Connected(DmeClient client) => Owner(client)?.Connected(client);
        public void Event(DmeClient client, string transport, byte rtType, byte? pluginId, byte[] payload) =>
            Owner(client)?.Event(client, transport, rtType, pluginId, payload);
        public void Voice(DmeClient client, string transport, byte rtType, byte[] body) =>
            Owner(client)?.Voice(client, transport, rtType, body);

        /// <summary>Both worlds for the operator kill (docs/admin-cli.md).</summary>
        public IReadOnlyList<MagAdminGameplayHost> AdminGameplayHosts()
        {
            var hosts = new List<MagAdminGameplayHost> { new("gameplay", Main) };
            if (Extra is { } extra) hosts.Add(new MagAdminGameplayHost(ExtraWorldSettings.WorldName(ExtraGameType), extra));
            return hosts;
        }

        public async ValueTask DisposeAsync()
        {
            Task pending;
            LocalDmeHost extra;
            bool transport;
            lock (_gate)
            {
                if (_disposed) return;
                _disposed = true; pending = _extraStart; extra = _extra; _extra = null; transport = _transportStarted;
            }
            try { await pending.WaitAsync(TimeSpan.FromSeconds(10)); }
            catch (TimeoutException) { Logger.Error("Extra local world start did not finish before disposal."); }
            if (extra != null) await extra.DisposeAsync();
            await Main.DisposeAsync();
            if (_manager != null) DmeProgram.Managers.Remove(_applicationId);
            if (transport) await DmeProgram.TcpServer.Stop();
            if (DmeProgram.LocalGameplay == this) DmeProgram.LocalGameplay = null;
        }
    }

    /// <summary>
    /// The optional extra local world, from the environment. Only the opt-in 2.12 local gameplay
    /// (<c>MAG_V212_LOCAL_GAMEPLAY=1</c>, application 20231, protocol 1793) may name one, and only for
    /// Domination: <c>MAG_V212_DOMINATION_GAMEPLAY_HOST</c> (required to enable it),
    /// <c>MAG_V212_DOMINATION_GAMEPLAY_PORT</c> (default 31000), <c>MAG_V212_DOMINATION_MINIMUM_PLAYERS</c>
    /// (default 2), <c>MAG_V212_DOMINATION_MAXIMUM_PLAYERS</c> (humans, default 32) and
    /// <c>MAG_V212_DOMINATION_WORLD_CAPACITY</c> (Characters, default 256). Each side needs one human.
    /// The worker advertises its match profiles; it may serve only some faction pairs.
    /// </summary>
    public sealed record ExtraWorldSettings(string Host, int Port, int MinimumPlayers, int MaximumPlayers, int WorldCapacity)
    {
        public const string HostVariable = "MAG_V212_DOMINATION_GAMEPLAY_HOST";
        public const int GameType = 2;
        public static string WorldName(int gameType) => gameType == GameType ? "domination" : "extra";

        /// <summary>Null when no extra world is configured. Invalid or unqualified settings throw.</summary>
        public static ExtraWorldSettings FromEnvironment(Func<string, string> read, int applicationId, uint protocol)
        {
            string host = read(HostVariable);
            if (string.IsNullOrEmpty(host))
            {
                foreach (var name in new[] { "MAG_V212_DOMINATION_GAMEPLAY_PORT", "MAG_V212_DOMINATION_MINIMUM_PLAYERS",
                    "MAG_V212_DOMINATION_MAXIMUM_PLAYERS", "MAG_V212_DOMINATION_WORLD_CAPACITY" })
                    if (!string.IsNullOrEmpty(read(name))) throw new InvalidDataException(name + " requires " + HostVariable + ".");
                return null;
            }
            if (applicationId != 20231 || protocol != 1793 || read(MagRetail212CharacterProfile.LocalGameplayVariable) != "1" ||
                read("MAG_LOCAL_DME") != "1" || !string.IsNullOrEmpty(read("MAG_WORLD_REGISTRY")))
                throw new InvalidDataException(HostVariable + " requires application 20231, protocol 1793, MAG_LOCAL_DME=1, " +
                    MagRetail212CharacterProfile.LocalGameplayVariable + "=1 and no MAG_WORLD_REGISTRY.");
            if (host.Length > 253 || host.Any(c => !(char.IsAsciiLetterOrDigit(c) || c == '.' || c == '-')))
                throw new InvalidDataException(HostVariable + " must be a host name.");
            int Number(string name, int fallback, int min, int max)
            {
                string value = read(name);
                if (string.IsNullOrEmpty(value)) return fallback;
                if (!int.TryParse(value, System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out int number) ||
                    number < min || number > max)
                    throw new InvalidDataException($"{name} must be {min}..{max}.");
                return number;
            }
            int port = Number("MAG_V212_DOMINATION_GAMEPLAY_PORT", 31000, 1, 65535);
            int maximum = Number("MAG_V212_DOMINATION_MAXIMUM_PLAYERS", 32, 2, MagWorldCapacity.LegacyWorldCharacters);
            int minimum = Number("MAG_V212_DOMINATION_MINIMUM_PLAYERS", 2, 2, maximum);
            int capacity = Number("MAG_V212_DOMINATION_WORLD_CAPACITY", MagWorldCapacity.MaximumWorldCharacters, maximum, MagWorldCapacity.MaximumWorldCharacters);
            return new ExtraWorldSettings(host, port, minimum, maximum, capacity);
        }

        public LocalDmeHostOptions Options(IPAddress address, ushort gameTcpPort) =>
            new(20231, GameType, MinimumPlayers, MaximumPlayers, new[] { 1, 1 }, new[] { 0, 1, 2 }, address, gameTcpPort,
                worldCapacity: WorldCapacity)
            { GameplayProtocol = 1793, PartialFactionPairs = true };
    }
}
