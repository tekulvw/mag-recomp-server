using System.Collections.Concurrent;
using System.Net;
using System.Text;
using DotNetty.Buffers;
using DotNetty.Transport.Bootstrapping;
using DotNetty.Transport.Channels;
using DotNetty.Transport.Channels.Sockets;
using RT.Models;
using RT.Models.MAG;
using Server.Common.Stream;
using Server.Medius;
using Server.Pipeline.Tcp;
using MediusProgram = Server.Medius.Program;

// Synthetic loopback only. Production codecs, MAS dispatch, channel tick/expiry
// and disconnect cleanup; seed the already-negotiated app instead of running
// the database-backed bootstrap. No game inputs, live account or cluster access.
// Linux: dotnet run --project horizon/Tests.MagPlugin -- "2.12 TCP"
internal static class MapsMasTransportChecks
{
    public static void Check(bool ok, string message) { if (!ok) throw new Exception(message); }
    public static RT_MSG_CLIENT_APP_TO_PLUGIN Envelope(MagMessage message)
    {
        var payload = MagMessageCodec.SerializeForProtocol(message, 20231, 1793);
        using var stream = new MemoryStream();
        using (var writer = new BinaryWriter(stream, Encoding.UTF8, true))
        { writer.Write((ushort)payload.Length); writer.Write((byte)0); writer.Write(payload); }
        stream.Position = 0;
        using var reader = new MessageReader(stream);
        var envelope = new RT_MSG_CLIENT_APP_TO_PLUGIN(); envelope.Deserialize(reader);
        Check(envelope.IsValid, "Fixture envelope invalid"); return envelope;
    }
    public static MagRetailNpAuthenticateRequest Auth()
    {
        var request = new MagRetailNpAuthenticateRequest { FullTicketSize = 12, TicketChunkSize = 12, LastMessage = true };
        Encoding.ASCII.GetBytes("synthetic212").CopyTo(request.TicketChunk, 0); return request;
    }
    public static void Pipeline(IChannel channel, ScertServerHandler handler)
    {
        var negotiated = new Server.Pipeline.Attribute.ScertClientAttribute { MediusVersion = 112 };
        negotiated.CipherService.EnableEncryption = false;
        channel.GetAttribute(Server.Pipeline.Constants.SCERT_CLIENT).Set(negotiated);
        channel.Pipeline.AddLast(new ScertEncoder(), new ScertIEnumerableEncoder(),
            new ScertTcpFrameDecoder(ByteOrder.LittleEndian, 16384, 1, 2, 0, 0, false),
            new ScertDecoder(), new ScertMultiAppDecoder(), handler);
    }
    public static void Run() => RunAsync().GetAwaiter().GetResult();

    private static async Task RunAsync()
    {
        string directory = Path.Combine(Path.GetTempPath(), "mag-lifecycle-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(directory);
        var previousSettings = MediusProgram.Settings;
        var previousPlugins = MediusProgram.Plugins;
        var previousRegistry = MediusProgram.MagLoginTickets;
        var previousRsaKey = Server.Pipeline.Attribute.ScertClientAttribute.DefaultRsaAuthKey;
        try
        {
            var settings = new Server.Medius.Config.ServerSettings();
            MediusProgram.Settings = settings;
            Server.Pipeline.Attribute.ScertClientAttribute.DefaultRsaAuthKey = settings.DefaultKey;
            settings.MagApplicationId = 20231; settings.MagProtocolVersion = 1793;
            settings.EnableMagDevelopmentAuth = true; settings.EnableMagCharacterStorage = true;
            settings.EnableMagAccountLogin = true; settings.EnableMagCharacterData = true;
            settings.EnableMagCharacterCatalogs = false; settings.MagCharacterStorePath = Path.Combine(directory, "characters.json");
            MediusProgram.Plugins = new Server.Plugins.PluginsManager(Path.Combine(directory, "absent-plugins"));
            MediusProgram.MagLoginTickets = new MagLoginRegistry();
            Check(MediusProgram.CharacterDatabase == null && MediusProgram.PortalTickets == null,
                "Fixture requires isolated JSON storage and development authentication");
            Check(MediusProgram.CreateCharacterStore().ReadForAccount("synthetic212").Count == 0,
                "Synthetic actor is not initially empty");
            settings.EnableMagPluginAdapter = true; settings.EnableMagMasAdapter = false;
            await using (var maps = new TestMas())
            {
                var endpoint = await maps.Listen();
                await using var client = await Client.Open(endpoint);
                Check(await client.Send(new MagHello()) is MagRetailMapsHelloResponse, "MAPS hello");
                Check(await client.Send(Auth()) is MagRetailNpAuthenticateResponse { Success: true }, "MAPS auth");
                Check(await client.Send(new MagRetailUniverseListRequest()) is MagRetailUniverseListResponse { Success: true }, "MAPS universe");
                await client.Send(new MagNewsEulaRequest { Language = "english" }, 2);
                Check(await client.Send(new MagCharacterListRequest()) is MagRetailCharacterListResponse { CharacterCount: 3 }, "MAPS list");
                await Task.Delay(300);
                Check(client.Channel.Active && maps.ActiveCount == 1 && maps.InactiveEvents == 0, "Server closed MAPS after list");
                Check(await client.Send(new MagKeepAlive()) is MagKeepAlive, "MAPS keepalive after list");
                await client.Channel.CloseAsync();
                await maps.WaitInactive();
                Check(maps.ActiveCount == 0 && maps.DataCount == 0, "MAPS client-close cleanup");
            }
            settings.EnableMagPluginAdapter = false; settings.EnableMagMasAdapter = true;
            await using (var mas = new TestMas())
            {
                var endpoint = await mas.Listen();
                uint id;
                await using (var client = await Client.Open(endpoint))
                {
                    await AuthenticateMas(client);
                    var created = await client.Send(new MagCreateCharacterRequest { AccountName = "synthetic212!0", Faction = 1, UniverseId = 26, TransactionId = 31 }) as MagCreateCharacterResponse;
                    Check(created is { Result: MagNetResult.Success, TransactionId: 31 }, "Fresh MAS create after MAPS close: result=" + created?.Result + " state=" + mas.SessionStatus);
                    var login = await client.Send(Login()) as MagRetailAccountLoginResponse;
                    Check(login is { Result: 1 } && login.AccountId != 0, "MAS login after create"); id = login.AccountId;
                    // A request for a different character gets no invented record.
                    // The following keepalive establishes that both queued requests were processed.
                    await client.Channel.WriteAndFlushAsync(Envelope(new MagCharacterDataRequest { QueryKind = 2, AccountId = id + 1, RequestId = 6, TransactionId = 40 }));
                    Check(await client.Send(new MagKeepAlive()) is MagKeepAlive, "Wrong character data request received a record");
                    Check(await client.Send(new MagCharacterDataRequest { QueryKind = 2, AccountId = id, RequestId = 7, TransactionId = 41 }) is MagCharacterDataResponse { Success: true, RequestId: 7, TransactionId: 41 } data &&
                        data.Record.Name == "synthetic212!0" && data.Record.AccountId == id, "MAS character data identity and request correlation");
                    await client.Channel.CloseAsync(); await mas.WaitInactive();
                }
                await using (var client = await Client.Open(endpoint))
                {
                    await AuthenticateMas(client);
                    var login = await client.Send(Login()) as MagRetailAccountLoginResponse;
                    Check(login is { Result: 1 } && login.AccountId == id, "New-channel re-login");
                    Check(await client.Send(new MagCharacterDataRequest { QueryKind = 2, AccountId = id, RequestId = 8, TransactionId = 42 }) is MagCharacterDataResponse { Success: true, RequestId: 8, TransactionId: 42 } data &&
                        data.Record.Name == "synthetic212!0" && data.Record.AccountId == id, "New-channel character data identity and request correlation");
                    await client.Channel.CloseAsync(); await mas.WaitInactive();
                    Check(mas.ActiveCount == 0 && mas.DataCount == 0, "Fresh MAS channel cleanup");
                    // MAS credentials remain pending for the later MLS handoff;
                    // this test has never bound an MLS channel lease.
                    Check(!MediusProgram.MagLoginTickets.IsAccountOnline(id, DateTime.UtcNow), "A channel-bound login lease remained");
                }
                var store = MediusProgram.CreateCharacterStore();
                var stored = store.ReadForAccount("synthetic212").Single();
                Check(stored.Account == "synthetic212" && stored.Name == "synthetic212!0" && stored.Id == id &&
                    stored.Slot == 0 && stored.Faction == 1, "Persisted account, character, slot or faction changed");
                Check(store.ReadForAccount("other-account").Count == 0, "Another synthetic account was touched");
            }
        }
        finally
        {
            MediusProgram.Settings = previousSettings;
            MediusProgram.Plugins = previousPlugins;
            MediusProgram.MagLoginTickets = previousRegistry;
            Server.Pipeline.Attribute.ScertClientAttribute.DefaultRsaAuthKey = previousRsaKey;
            Directory.Delete(directory, true);
        }
    }
    static MagRetailAccountLoginRequest Login() => new() { VersionMajor = 3, VersionMinor = 3, VersionBuild = 1, AccountName = "synthetic212!0" };
    static async Task AuthenticateMas(Client client)
    {
        Check(await client.Send(new MagHello()) is MagProtocolInfo { ProtocolVersion: 1793 }, "MAS hello");
        await client.Channel.WriteAndFlushAsync(Envelope(new MagProtocolInfo { ProtocolVersion = 1793 }));
        Check(await client.Send(Auth()) is MagRetailNpAuthenticateResponse { Success: true }, "MAS auth");
    }
    private sealed class TestMas : MAS, IAsyncDisposable
    {
        readonly CancellationTokenSource stop = new(); Task loop;
        public int InactiveEvents;
        public int ActiveCount => _scertHandler.GetChannels().Length;
        public int DataCount => _channelDatas.Count;
        public string SessionStatus => string.Join(",", _channelDatas.Values.Select(d => d.MagMasSession.State + "/" + d.MagMasSession.StorageStatus));
        public async Task<IPEndPoint> Listen()
        {
            _bossGroup = new MultithreadEventLoopGroup(1); _workerGroup = new MultithreadEventLoopGroup(1);
            _scertHandler = new ScertServerHandler();
            _scertHandler.OnChannelActive = channel => _channelDatas.TryAdd(channel.Id.AsLongText(), new ChannelData { ApplicationId = 20231, State = ClientState.CONNECTED });
            _scertHandler.OnChannelMessage = (channel, message) => _channelDatas[channel.Id.AsLongText()].RecvQueue.Enqueue(message);
            _scertHandler.OnChannelInactive = channel => { Interlocked.Increment(ref InactiveEvents); _disconnectedQueue.Enqueue(channel); };
            _boundChannel = await new ServerBootstrap().Group(_bossGroup, _workerGroup).Channel<TcpServerSocketChannel>()
                .ChildHandler(new ActionChannelInitializer<ISocketChannel>(channel => MapsMasTransportChecks.Pipeline(channel, _scertHandler)))
                .BindAsync(new IPEndPoint(IPAddress.Loopback, 0));
            loop = Task.Run(async () => { while (!stop.IsCancellationRequested) { await Tick(); await Task.Delay(5); } });
            return (IPEndPoint)_boundChannel.LocalAddress;
        }
        public async Task WaitInactive()
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
            while (ActiveCount != 0 || DataCount != 0) { deadline.Token.ThrowIfCancellationRequested(); await Task.Delay(5); }
        }
        public async ValueTask DisposeAsync() { stop.Cancel(); try { if (loop != null) await loop; } finally { await Stop(); stop.Dispose(); } }
    }
    private sealed class Client : IAsyncDisposable
    {
        public IChannel Channel; readonly MultithreadEventLoopGroup group = new(1);
        readonly ConcurrentQueue<RT_MSG_SERVER_PLUGIN_TO_APP> replies = new();
        public static async Task<Client> Open(IPEndPoint endpoint)
        {
            var client = new Client(); var handler = new ScertServerHandler();
            handler.OnChannelMessage = (_, message) => { if (message is RT_MSG_SERVER_PLUGIN_TO_APP reply) client.replies.Enqueue(reply); };
            try
            {
                client.Channel = await new Bootstrap().Group(client.group).Channel<TcpSocketChannel>()
                    .Handler(new ActionChannelInitializer<ISocketChannel>(channel => MapsMasTransportChecks.Pipeline(channel, handler))).ConnectAsync(endpoint);
                return client;
            }
            catch { await client.DisposeAsync(); throw; }
        }
        public async Task<MagMessage> Send(MagMessage message, int count = 1)
        {
            await Channel.WriteAndFlushAsync(MapsMasTransportChecks.Envelope(message)); MagMessage result = null;
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
            for (int i = 0; i < count; i++)
            {
                RT_MSG_SERVER_PLUGIN_TO_APP reply;
                while (!replies.TryDequeue(out reply)) { deadline.Token.ThrowIfCancellationRequested(); await Task.Delay(5); }
                MapsMasTransportChecks.Check(MagMessageCodec.TryParseForProtocol(reply.Payload, 20231, 1793, out result), "Reply codec");
            }
            return result;
        }
        public async ValueTask DisposeAsync() { if (Channel != null) await Channel.CloseAsync(); await group.ShutdownGracefullyAsync(TimeSpan.FromMilliseconds(10), TimeSpan.FromSeconds(1)); }
    }
}
