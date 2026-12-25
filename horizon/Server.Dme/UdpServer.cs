using DotNetty.Common.Internal.Logging;
using DotNetty.Common.Utilities;
using DotNetty.Handlers.Logging;
using DotNetty.Transport.Bootstrapping;
using DotNetty.Transport.Channels;
using DotNetty.Transport.Channels.Sockets;
using Microsoft.VisualBasic.FileIO;
using RT.Common;
using RT.Cryptography;
using RT.Models;
using Server.Common;
using Server.Pipeline.Tcp;
using Server.Pipeline.Udp;
using Server.Dme.Models;
using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Linq;
using System.Net;
using System.Text;
using System.Threading.Tasks;
using Server.Dme.PluginArgs;
using Server.Plugins.Interface;
using Server.Pipeline.Attribute;
using System.Net.Sockets;

namespace Server.Dme
{
    public class UdpServer
    {
        static readonly IInternalLogger Logger = InternalLoggerFactory.GetInstance<UdpServer>();


        public int Port { get; protected set; } = -1;

        protected static readonly  IEventLoopGroup _workerGroup = new MultithreadEventLoopGroup();
        protected IChannel _boundChannel = null;
        protected ScertDatagramHandler _scertHandler = null;

        protected ClientObject ClientObject { get; set; } = null;
        protected EndPoint AuthenticatedEndPoint { get; set; } = null;
        /// <summary>Game messages refused because the client's UDP source changed.</summary>
        public UdpSourceDrops SourceDrops { get; } = new UdpSourceDrops();
        /// <summary>Milliseconds for <see cref="SourceDrops"/>; checks replace it.</summary>
        public Func<long> Clock { get; set; } = () => Environment.TickCount64;

        private ConcurrentQueue<ScertDatagramPacket> _recvQueue = new ConcurrentQueue<ScertDatagramPacket>();
        private ConcurrentQueue<ScertDatagramPacket> _sendQueue = new ConcurrentQueue<ScertDatagramPacket>();

        private BaseScertMessage _lastMessage { get; set; } = null;

        #region Port Management

        private static ConcurrentDictionary<int, UdpServer> _portToServer = new ConcurrentDictionary<int, UdpServer>();
        /// <summary>UDP ports currently held by DME clients.</summary>
        public static int PortsInUse => _portToServer.Count;

        private void RegisterPort()
        {
            int last = Program.Settings.UDPPortLast;
            for (int i = Program.Settings.UDPPort; last <= 0 || i <= last; ++i)
            {
                if (i > ushort.MaxValue)
                    break;
                if (_portToServer.TryAdd(i, this))
                {
                    Port = i;
                    return;
                }
            }
            Logger.Warn($"No DME UDP port free: first={Program.Settings.UDPPort} last={last} in_use={_portToServer.Count}");
        }

        private void FreePort()
        {
            if (Port < 0)
                return;

            _portToServer.TryRemove(Port, out _);
        }

        #endregion

        public UdpServer(ClientObject clientObject)
        {
            this.ClientObject = clientObject;
            RegisterPort();
        }

        /// <summary>
        /// Start the Dme Udp Client Server.
        /// </summary>
        public virtual async Task Start()
        {
            // Never advertise a port outside the forwarded range.
            if (Port < 0)
                throw new InvalidOperationException("No DME UDP port is free in the configured range.");
            _scertHandler = new ScertDatagramHandler();

            //
            _scertHandler.OnChannelActive = channel =>
            {
                // get scert client
                if (!channel.HasAttribute(Pipeline.Constants.SCERT_CLIENT))
                    channel.GetAttribute(Pipeline.Constants.SCERT_CLIENT).Set(new ScertClientAttribute());
                var scertClient = channel.GetAttribute(Pipeline.Constants.SCERT_CLIENT).Get();

                // pass medius version
                scertClient.MediusVersion = ClientObject.MediusVersion;
            };

            // Queue all incoming messages
            _scertHandler.OnChannelMessage += (channel, message) =>
            {
                _recvQueue.Enqueue(message);
                ClientObject?.OnRecv(message);
            };

            var bootstrap = new Bootstrap();
            bootstrap
                .Group(_workerGroup)
                .ChannelFactory(() =>
                {
                    var socket = new Socket(AddressFamily.InterNetwork, SocketType.Dgram, ProtocolType.Udp);
                    //socket.DualMode = false;
                    return new SocketDatagramChannel(socket);
                })
                .Handler(new LoggingHandler(LogLevel.INFO))
                .Handler(new ActionChannelInitializer<IChannel>(channel =>
                {
                    IChannelPipeline pipeline = channel.Pipeline;

                    pipeline.AddLast(new ScertDatagramEncoder(Constants.MEDIUS_UDP_MESSAGE_MAXLEN));
                    pipeline.AddLast(new ScertDatagramIEnumerableEncoder(Constants.MEDIUS_UDP_MESSAGE_MAXLEN));
                    pipeline.AddLast(new ScertDatagramDecoder());
                    //pipeline.AddLast(new ScertDecoder());
                    pipeline.AddLast(new ScertDatagramMultiAppDecoder());
                    pipeline.AddLast(_scertHandler);
                }));

            _boundChannel = await bootstrap.BindAsync(Port);
        }

        /// <summary>
        /// Stop the server.
        /// </summary>
        public virtual async Task Stop()
        {
            LogSourceDrops(SourceDrops.Flush(Clock()));
            try
            {
                if (_boundChannel != null)
                {
                    var closeTask = _boundChannel.CloseAsync();
                    if (!await closeTask.TryAwait(TimeSpan.FromMilliseconds(2000)))
                        Logger.Warn("Timed out waiting for DME UDP bound channel close.");
                }
            }
            finally
            {
                FreePort();
            }
        }

        #region Message Processing

        protected void ProcessMessage(ScertDatagramPacket packet)
        {
            var message = packet.Message;
            var voiceDiagnostics = VoiceDiagnostics.Instance;
            if (voiceDiagnostics.Enabled)
                voiceDiagnostics.Observe(ClientObject?.DmeId ?? -1, "udp", message, ClientObject?.MediusVersion ?? 0, Environment.TickCount64);

            //
            switch (message)
            {
                case RT_MSG_CLIENT_CONNECT_AUX_UDP connectAuxUdp:
                    {
                        // The IDs in this message are guessable, so they cannot move a bound client to a new source.
                        if (Program.LocalGameplay != null && AuthenticatedEndPoint != null && !IsFromClientSource(packet, connect: true)) break;
                        var clientObject = Program.TcpServer.GetClientByScertId(connectAuxUdp.ScertId);
                        if (Program.LocalGameplay != null && (!Program.LocalGameplay.CanUse(ClientObject) || clientObject != ClientObject || ClientObject.DmeId != connectAuxUdp.PlayerId ||
                            connectAuxUdp.ApplicationId != ClientObject.ApplicationId || connectAuxUdp.WorldId != (uint)ClientObject.DmeWorld.WorldId)) break;
                        if (clientObject != ClientObject && ClientObject.DmeId != connectAuxUdp.PlayerId)
                            break;

                        //
                        AuthenticatedEndPoint = packet.Source;
                        SourceDrops.FromKnownSource(Clock());

                        ClientObject.RemoteUdpEndpoint = AuthenticatedEndPoint as IPEndPoint;
                        ClientObject.OnUdpConnected();

                        //
                        var msg = new RT_MSG_SERVER_CONNECT_ACCEPT_AUX_UDP()
                        {
                            PlayerId = (ushort)ClientObject.DmeId,
                            ScertId = ClientObject.ScertId,
                            PlayerCount = (ushort)ClientObject.DmeWorld.Clients.Count,
                            EndPoint = ClientObject.RemoteUdpEndpoint
                        };

                        // Send it twice in case of packet loss
                        //_boundChannel.WriteAndFlushAsync(new ScertDatagramPacket(msg, packet.Source));
                        _boundChannel.WriteAndFlushAsync(new ScertDatagramPacket(msg, packet.Source));
                        break;
                    }
                case RT_MSG_SERVER_ECHO serverEchoReply:
                    {

                        break;
                    }
                case RT_MSG_CLIENT_ECHO clientEcho:
                    {
                        SendTo(new RT_MSG_CLIENT_ECHO() { Value = clientEcho.Value }, packet.Source);
                        break;
                    }
                case RT_MSG_CLIENT_APP_TO_PLUGIN plugin:
                    {
                        if (Program.LocalGameplay == null || !IsFromClientSource(packet) ||
                            !ClientObject.IsAuthenticated || !plugin.IsValid || plugin.PluginId != 1) break;
                        Program.LocalGameplay.Event(ClientObject, "udp", (byte)message.Id, plugin.PluginId, plugin.Payload); break;
                    }
                case RT_MSG_CLIENT_APP_BROADCAST clientAppBroadcast:
                    {
                        if (!IsFromClientSource(packet))
                            break;

                        if (Program.LocalGameplay != null) { Program.LocalGameplay.Event(ClientObject, "udp", (byte)message.Id, null, ScertApplicationBodyCodec.Serialize(clientAppBroadcast, ClientObject.MediusVersion)); break; }
                        ClientObject.DmeWorld?.BroadcastUdp(ClientObject, clientAppBroadcast.Payload);
                        break;
                    }
                case RT_MSG_CLIENT_APP_LIST clientAppList:
                    {
                        if (!IsFromClientSource(packet))
                            break;

                        if (Program.LocalGameplay != null) { Program.LocalGameplay.Event(ClientObject, "udp", (byte)message.Id, null, ScertApplicationBodyCodec.Serialize(clientAppList, ClientObject.MediusVersion)); break; }
                        ClientObject.DmeWorld?.SendUdpAppList(ClientObject, clientAppList.Targets, clientAppList.Payload);
                        break;
                    }
                case RT_MSG_CLIENT_APP_SINGLE clientAppSingle:
                    {
                        if (!IsFromClientSource(packet))
                            break;

                        if (Program.LocalGameplay != null) { Program.LocalGameplay.Event(ClientObject, "udp", (byte)message.Id, null, ScertApplicationBodyCodec.Serialize(clientAppSingle, ClientObject.MediusVersion)); break; }
                        ClientObject.DmeWorld?.SendUdpAppSingle(ClientObject, clientAppSingle.TargetOrSource, clientAppSingle.Payload);
                        break;
                    }
                case RT_MSG_CLIENT_APP_TOSERVER clientAppToServer:
                    {
                        if (!IsFromClientSource(packet))
                            break;

                        ProcessMediusMessage(clientAppToServer.Message);
                        break;
                    }

                case RT_MSG_CLIENT_DISCONNECT _:
                case RT_MSG_CLIENT_DISCONNECT_WITH_REASON _:
                    {

                        break;
                    }
                case RT_MSG_CLIENT_FLUSH_SINGLE clientFlushSingle:
                    {
                        
                        break;
                    }
                // Voice relay (docs/superpowers/specs/2026-11-25-voice-relay-design.md). With the
                // switch off this case never matches and group sends keep the default path.
                case RawScertMessage groupSend when Program.LocalGameplay != null && VoiceRelayOptions.Current.Enabled &&
                    VoiceGroupSend.IsTransport((byte)groupSend.Id):
                    {
                        if (!IsFromClientSource(packet) || ClientObject == null ||
                            !ClientObject.IsAuthenticated) break;
                        Program.LocalGameplay.Voice(ClientObject, "udp", (byte)groupSend.Id, groupSend.Contents ?? Array.Empty<byte>());
                        break;
                    }
                default:
                    {
                        Logger.Warn($"UNHANDLED MESSAGE: {message}");

                        break;
                    }
            }

            return;
        }

        /// <summary>True for a message from the source this client's UDP connect was accepted from.
        /// Refusals from any other source are counted and logged, and a client that moved for good has its
        /// match session ended (docs/configured-world-registry.md, "A client whose UDP source changes").</summary>
        private bool IsFromClientSource(ScertDatagramPacket packet, bool connect = false)
        {
            var known = AuthenticatedEndPoint;
            if (known == null)
                return false;
            if (known.Equals(packet.Source))
                return true;

            long now = Clock();
            bool sameAddress = known is IPEndPoint a && packet.Source is IPEndPoint b && a.Address.Equals(b.Address);
            LogSourceDrops(SourceDrops.Refused(sameAddress, connect, now));
            // The host says no unless the client is in a match over a live TCP connection, and only yes once.
            if (Program.EndMovedUdpSessions && SourceDrops.HasMoved(packet.Source, sameAddress, now, out string evidence) &&
                Program.LocalGameplay?.EndMovedSession(ClientObject) == true)
                Logger.Warn($"{UdpSourceDrops.EndedLogPrefix} player={ClientObject} reason={UdpSourceDrops.EndedReason} {evidence} address=same tcp=active");
            return false;
        }

        private void LogSourceDrops(string counts)
        {
            if (counts != null)
                Logger.Warn($"{UdpSourceDrops.LogPrefix} player={ClientObject} {counts} tcp={(ClientObject?.Tcp?.Active == true ? "active" : "closed")}");
        }

        protected virtual void ProcessMediusMessage(BaseMediusMessage message)
        {
            if (message == null)
                return;
        }

        #endregion

        #region Send

        private void SendTo(BaseScertMessage message, EndPoint target)
        {
            if (target == null)
                return;

            _sendQueue.Enqueue(new ScertDatagramPacket(message, target));
        }

        public void Send(BaseScertMessage message)
        {
            if (AuthenticatedEndPoint == null)
                return;

            _sendQueue.Enqueue(new ScertDatagramPacket(message, AuthenticatedEndPoint));
        }

        public void Send(IEnumerable<BaseScertMessage> messages)
        {
            if (AuthenticatedEndPoint == null)
                return;

            foreach (var message in messages)
                _sendQueue.Enqueue(new ScertDatagramPacket(message, AuthenticatedEndPoint));
        }

        public Task SendImmediate(BaseScertMessage message)
        {
            if (AuthenticatedEndPoint == null || _boundChannel == null)
                return Task.CompletedTask;

            return _boundChannel.WriteAndFlushAsync(new ScertDatagramPacket(message, AuthenticatedEndPoint));
        }

        public Task SendImmediate(IEnumerable<BaseScertMessage> messages)
        {
            if (AuthenticatedEndPoint == null || _boundChannel == null)
                return Task.CompletedTask;

            return _boundChannel.WriteAndFlushAsync(messages.Select(x => new ScertDatagramPacket(x, AuthenticatedEndPoint)));
        }

        #endregion

        #region Tick

        public async Task HandleIncomingMessages()
        {
            if (_boundChannel == null || !_boundChannel.Active)
                return;

            try
            {
                // Process all messages in queue
                while (_recvQueue.TryDequeue(out var message))
                {
                    try
                    {
                        // Every message counts, also one a plugin takes or no case handles.
                        if (AuthenticatedEndPoint?.Equals(message.Source) == true)
                            SourceDrops.FromKnownSource(Clock());
                        if (!await PassMessageToPlugins(_boundChannel, ClientObject, message, true))
                            ProcessMessage(message);
                    }
                    catch (Exception e)
                    {
                        Logger.Error(e);
                    }
                }
            }
            catch (Exception e)
            {
                Logger.Error(e);
            }
        }

        public async Task HandleOutgoingMessages()
        {
            if (_boundChannel == null || !_boundChannel.Active)
                return;

            //
            List<ScertDatagramPacket> responses = new List<ScertDatagramPacket>();

            try
            {
                // Send if writeable
                if (_boundChannel.IsWritable)
                {
                    // Add send queue to responses
                    while (_sendQueue.TryDequeue(out var message))
                    {
                        if (!await PassMessageToPlugins(_boundChannel, ClientObject, message, false))
                            responses.Add(message);
                    }

                    //
                    if (responses.Count > 0)
                        await _boundChannel.WriteAndFlushAsync(responses);
                }
            }
            catch (Exception e)
            {
                Logger.Error(e);
            }
        }

        #endregion

        protected async Task<bool> PassMessageToPlugins(IChannel clientChannel, ClientObject clientObject, ScertDatagramPacket packet, bool isIncoming)
        {
            var message = packet.Message;
            var onMsg = new OnMessageArgs(isIncoming)
            {
                Player = clientObject,
                Channel = clientChannel,
                Message = message
            };

            var onUdpMsg = new OnUdpMsg(isIncoming)
            {
                Player = this.ClientObject,
                Packet = packet,
            };

            // go from lowest form upwards
            await Program.Plugins.OnEvent(PluginEvent.DME_GAME_ON_RECV_UDP, onUdpMsg);
            if (onUdpMsg.Ignore)
                return true;

            await Program .Plugins.OnMessageEvent(message.Id, onMsg);
            if (onMsg.Ignore)
                return true;

            // Send medius message to plugins
            if (message is RT_MSG_CLIENT_APP_TOSERVER clientApp)
            {
                var onMediusMsg = new OnMediusMessageArgs(isIncoming)
                {
                    Player = clientObject,
                    Channel = clientChannel,
                    Message = clientApp.Message
                };
                await Program .Plugins.OnMediusMessageEvent(clientApp.Message.PacketClass, clientApp.Message.PacketType, onMediusMsg);
                if (onMediusMsg.Ignore)
                    return true;
            }
            else if (message is RT_MSG_SERVER_APP serverApp)
            {
                var onMediusMsg = new OnMediusMessageArgs(isIncoming)
                {
                    Player = clientObject,
                    Channel = clientChannel,
                    Message = serverApp.Message
                };
                await Program .Plugins.OnMediusMessageEvent(serverApp.Message.PacketClass, serverApp.Message.PacketType, onMediusMsg);
                if (onMediusMsg.Ignore)
                    return true;
            }

            return false;
        }

    }
}
