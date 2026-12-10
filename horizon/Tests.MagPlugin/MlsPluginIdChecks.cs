using RT.Models;
using RT.Models.MAG;
using Server.Common.Stream;
using Server.Medius;

// Invented accounts, transaction ids and payload bytes built in memory; no client data or real stores.
internal static partial class LeadershipProgressionChecks
{
    // The retail client sends its Medius plugin messages with the id it last received, and its
    // clan library stays silent while that id is 0, so every retail MLS reply carries a non-zero id.
    public static void MlsPluginId() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json")) { ProgressionCatalog = Load(directory, Catalog()) };
        Create(store, "alpha", "Alpha");
        Check(MagPluginRouting.RetailMlsPluginId != 0 && MagPluginRouting.MlsPluginId(20231) == MagPluginRouting.RetailMlsPluginId &&
            MagPluginRouting.MlsPluginId(20230) == 0, "Retail MLS must use a non-zero plugin id and the prototype must keep 0");
        Check(MagPluginRouting.ToMlsClient(new MagKeepAlive(), 20231).PluginId == MagPluginRouting.RetailMlsPluginId &&
            MagPluginRouting.ToMlsClient(new MagKeepAlive(), 20230).PluginId == 0, "MLS envelope helper used the wrong plugin id");

        WithApplication(20231, () =>
        {
            byte id = MagPluginRouting.RetailMlsPluginId;
            var now = DateTime.UtcNow;
            var registry = new MagLoginRegistry();
            var ticket = registry.IssueForAccount("alpha", 1, 1, now);
            var session = new MagMlsSession { CharacterStore = store };
            Check(session.TryBind(new RT_MSG_CLIENT_CONNECT_TCP { AppId = 20231, TargetWorldId = 1, AccessToken = ticket.AccessToken, SessionKey = ticket.SessionKey },
                registry, "synthetic-plugin-id-channel", now) && session.Accept(now) && session.CompleteTransport(now), "Synthetic MLS transport setup failed");

            // The hello precedes any reply, so it carries 0; the protocol reply already carries the MLS id.
            var protocol = session.HandleMany(PluginEnvelope(new MagHello(), 20231, 0), now);
            Check(protocol.Count == 1 && protocol[0].PluginId == id && MagMessageCodec.TryParseForApplication(protocol[0].Payload, 20231, out var info) &&
                info is MagProtocolInfo, "The retail protocol reply did not carry the MLS plugin id");

            // From then on the client echoes the id, and every handled request is answered with it.
            session.HandleMany(PluginEnvelope(new MagProtocolInfo { ProtocolVersion = Server.Medius.Program.Settings.MagProtocolVersion }, 20231, id), now);
            Check(session.State == MagMlsSession.SessionState.Ready && session.LastRefusal == null, "The echoed plugin id did not finish the MLS handshake");
            var keepAlive = session.HandleMany(PluginEnvelope(new MagKeepAlive(), 20231, id), now);
            Check(keepAlive.Count == 1 && keepAlive[0].PluginId == id, "Keepalive with the echoed id was not answered with the MLS id");
            var card = session.HandleMany(PluginEnvelope(new MagCharacterDataRequest { TransactionId = 4, QueryKind = 2, AccountId = 1, RequestId = 1 }, 20231, id), now);
            Check(card.Count == 1 && card[0].PluginId == id && MagMessageCodec.TryParseForApplication(card[0].Payload, 20231, out var data) &&
                data is MagCharacterDataResponse { Success: true }, "Character data with the echoed id was not answered with the MLS id");
            var logout = session.HandleMany(PluginEnvelope(new MagRetailAccountLogoutRequest { TransactionId = 5 }, 20231, id), now);
            Check(logout.Count == 1 && logout[0].PluginId == id, "Logout was not answered with the MLS id");
            // A message still in flight with 0 when the first reply arrived is answered too.
            var late = session.HandleMany(PluginEnvelope(new MagKeepAlive(), 20231, 0), now);
            Check(late.Count == 1 && late[0].PluginId == id, "A late plugin-0 keepalive went unanswered");

            // Any other id is refused visibly, and an unknown type is reported with its first bytes.
            Check(session.HandleMany(PluginEnvelope(new MagKeepAlive(), 20231, (byte)(id + 1)), now).Count == 0 &&
                session.LastRefusal == $"unexpected-plugin-id={id + 1}", "A foreign plugin id was not refused visibly");
            byte[] unknown = { 0x7F, 0xF0, 0x02, 0x00, 0x00, 0x00, 0x09 };
            Check(session.HandleMany(RawEnvelope(unknown, id), now).Count == 0 && session.LastRefusal == "unknown-or-malformed-type",
                "An unknown plugin type was not reported");
            // A short unknown body keeps its hex; a long one is redacted to a digest (see PayloadLogChecks).
            Check(session.PayloadHead(unknown) == "7ff00200000009" &&
                session.PayloadHead(Enumerable.Repeat((byte)0xAB, 70).ToArray()).StartsWith("redacted(unknown,hmac=", StringComparison.Ordinal),
                "Unhandled payload hex head is wrong");
            Check(session.HandleMany(PluginEnvelope(new MagKeepAlive(), 20231, id), now).Count == 1 && session.LastRefusal == null,
                "The refusal reason outlived its message");

            // MAS takes the same pair, because the client keeps the id across its Medius connections.
            var mas = new MagMasSession { DevelopmentAuthEnabled = true, AccountLoginEnabled = true, CharacterStore = store, LoginRegistry = registry };
            var masReply = mas.HandleMany(true, 20231, PluginEnvelope(new MagHello(), 20231, id), now);
            Check(masReply.Count == 1 && masReply[0].PluginId == 0, "Retail MAS refused the echoed MLS plugin id");
            Check(new MagMasSession { DevelopmentAuthEnabled = true }.HandleMany(true, 20231, PluginEnvelope(new MagHello(), 20231, (byte)(id + 1)), now).Count == 0,
                "Retail MAS accepted a foreign plugin id");
        });

        WithApplication(20230, () =>
        {
            var now = DateTime.UtcNow;
            var registry = new MagLoginRegistry();
            var ticket = registry.IssueForAccount("alpha", 1, 1, now);
            var session = new MagMlsSession { CharacterStore = store };
            Check(session.TryBind(new RT_MSG_CLIENT_CONNECT_TCP { AppId = 20230, TargetWorldId = 1, AccessToken = ticket.AccessToken, SessionKey = ticket.SessionKey },
                registry, "synthetic-prototype-channel", now) && session.Accept(now) && session.CompleteTransport(now), "Synthetic prototype MLS setup failed");
            Check(session.HandleMany(PluginEnvelope(new MagHello(), 20230, MagPluginRouting.RetailMlsPluginId), now).Count == 0,
                "The prototype accepted the retail MLS plugin id");
            var protocol = session.HandleMany(PluginEnvelope(new MagHello(), 20230, 0), now);
            Check(protocol.Count == 1 && protocol[0].PluginId == 0, "Prototype MLS replies must keep plugin id 0");
            Check(new MagMasSession { DevelopmentAuthEnabled = true }.HandleMany(true, 20230, PluginEnvelope(new MagHello(), 20230, MagPluginRouting.RetailMlsPluginId), now).Count == 0,
                "Prototype MAS accepted the retail MLS plugin id");
        });
    });

    // Retail clan list: MAG type 01FC, then a little-endian clan body. Every account is in no clan.
    public static void RetailClanList() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json")) { ProgressionCatalog = Load(directory, Catalog()) };
        Create(store, "alpha", "Alpha");
        static byte[] Request(uint requestId, uint accountId, byte clanType = 0x02) =>
            new byte[] { 0x01, 0xFC, clanType }.Concat(BitConverter.GetBytes(requestId)).Concat(BitConverter.GetBytes(accountId)).ToArray();
        Check(BitConverter.IsLittleEndian, "Synthetic clan requests assume a little-endian host");

        // Request decode: exactly type 2, request id and account id, little-endian, retail only.
        byte[] wire = Request(0x11223344, 0x0A0B0C0D);
        Check(wire.SequenceEqual(new byte[] { 0x01, 0xFC, 0x02, 0x44, 0x33, 0x22, 0x11, 0x0D, 0x0C, 0x0B, 0x0A }), "Synthetic clan request layout is wrong");
        Check(MagRetailClanCodec.TryParseGetClanListRequest(wire, 20231, out var requestId, out var accountId) &&
            requestId == 0x11223344 && accountId == 0x0A0B0C0D, "Retail clan list request did not decode");
        Check(!MagRetailClanCodec.TryParseGetClanListRequest(wire[..10], 20231, out _, out _), "A short clan list request decoded");
        Check(!MagRetailClanCodec.TryParseGetClanListRequest(wire.Concat(new byte[] { 0 }).ToArray(), 20231, out _, out _), "A long clan list request decoded");
        Check(!MagRetailClanCodec.TryParseGetClanListRequest(Request(1, 1, 0x05), 20231, out _, out _), "Another clan type decoded as a clan list request");
        Check(!MagRetailClanCodec.TryReadClanType(wire, 20230, out _) && !MagRetailClanCodec.TryParseGetClanListRequest(wire, 20230, out _, out _),
            "The prototype claimed retail clan traffic");
        Check(!MagRetailClanCodec.TryReadClanType(new byte[] { 0x01, 0xFC }, 20231, out _), "A clan message without a clan type decoded");

        // Reply: 01FC, then type 2, the echoed request id, status 10 (no results) and the last-packet flag.
        Check(MagRetailClanCodec.SerializeNoClansResponse(0x11223344).SequenceEqual(
            new byte[] { 0x01, 0xFC, 0x02, 0x44, 0x33, 0x22, 0x11, 0x0A, 0x00, 0x00, 0x00, 0x01 }), "No-clans reply bytes are wrong");

        // Invitations request (0x0D), as logged by retail: type, request id 4, a zero byte, account 1.
        static byte[] Invitations(uint requestId, uint accountId) =>
            new byte[] { 0x01, 0xFC, 0x0D }.Concat(BitConverter.GetBytes(requestId)).Concat(new byte[] { 0 }).Concat(BitConverter.GetBytes(accountId)).ToArray();
        byte[] loggedInvitations = Convert.FromHexString("01fc0d040000000001000000");
        Check(Invitations(4, 1).SequenceEqual(loggedInvitations), "Synthetic clan invitations request layout is wrong");
        Check(MagRetailClanCodec.TryParseGetInvitationsRequest(loggedInvitations, 20231, out requestId, out accountId) &&
            requestId == 4 && accountId == 1, "Retail clan invitations request did not decode");
        Check(MagRetailClanCodec.TryParseGetInvitationsRequest(Invitations(0x11223344, 0x0A0B0C0D), 20231, out requestId, out accountId) &&
            requestId == 0x11223344 && accountId == 0x0A0B0C0D, "Retail clan invitations request fields did not decode");
        Check(!MagRetailClanCodec.TryParseGetInvitationsRequest(loggedInvitations[..11], 20231, out _, out _), "A short clan invitations request decoded");
        Check(!MagRetailClanCodec.TryParseGetInvitationsRequest(loggedInvitations.Concat(new byte[] { 0 }).ToArray(), 20231, out _, out _), "A long clan invitations request decoded");
        Check(!MagRetailClanCodec.TryParseGetInvitationsRequest(loggedInvitations, 20230, out _, out _), "The prototype claimed a clan invitations request");
        Check(!MagRetailClanCodec.TryParseGetClanListRequest(loggedInvitations, 20231, out _, out _), "A clan invitations request decoded as a clan list request");
        // Reply: 01FC, then type 0x0D, the echoed request id, status 9 (success, no invitations) and the last-packet flag.
        Check(MagRetailClanCodec.SerializeNoInvitationsResponse(4).SequenceEqual(
            new byte[] { 0x01, 0xFC, 0x0D, 0x04, 0x00, 0x00, 0x00, 0x09, 0x00, 0x00, 0x00, 0x01 }), "No-invitations reply bytes are wrong");

        // Lobby-entry request (0x14), as logged by retail: type, request id 2, then one byte 1.
        byte[] loggedLobbyEntry = Convert.FromHexString("01fc140200000001");
        Check(MagRetailClanCodec.TryParseLobbyEntryRequest(loggedLobbyEntry, 20231, out requestId) && requestId == 2,
            "Retail lobby-entry clan request did not decode");
        Check(!MagRetailClanCodec.TryParseLobbyEntryRequest(loggedLobbyEntry[..7], 20231, out _), "A short lobby-entry clan request decoded");
        Check(!MagRetailClanCodec.TryParseLobbyEntryRequest(loggedLobbyEntry.Concat(new byte[] { 0 }).ToArray(), 20231, out _), "A long lobby-entry clan request decoded");
        Check(!MagRetailClanCodec.TryParseLobbyEntryRequest(loggedLobbyEntry, 20230, out _), "The prototype claimed a lobby-entry clan request");
        // Reply: 01FC, then type 0x14, the echoed request id and status 0.
        Check(MagRetailClanCodec.SerializeLobbyEntryAck(0x11223344).SequenceEqual(
            new byte[] { 0x01, 0xFC, 0x14, 0x44, 0x33, 0x22, 0x11, 0x00, 0x00, 0x00, 0x00 }), "Lobby-entry clan ack bytes are wrong");

        WithApplication(20231, () =>
        {
            byte id = MagPluginRouting.RetailMlsPluginId;
            var now = DateTime.UtcNow;
            var registry = new MagLoginRegistry();
            var ticket = registry.IssueForAccount("alpha", 1, 1, now);
            var session = new MagMlsSession { CharacterStore = store };
            Check(session.TryBind(new RT_MSG_CLIENT_CONNECT_TCP { AppId = 20231, TargetWorldId = 1, AccessToken = ticket.AccessToken, SessionKey = ticket.SessionKey },
                registry, "synthetic-clan-channel", now) && session.Accept(now) && session.CompleteTransport(now), "Synthetic MLS transport setup failed");
            session.HandleMany(PluginEnvelope(new MagHello(), 20231, 0), now);
            Check(session.HandleMany(RawEnvelope(Request(1, session.AccountId), id), now).Count == 0 && session.LastRefusal == "clan-type=02-before-ready",
                "A clan request was answered before the MLS handshake finished");
            session.HandleMany(PluginEnvelope(new MagProtocolInfo { ProtocolVersion = Server.Medius.Program.Settings.MagProtocolVersion }, 20231, id), now);
            Check(session.State == MagMlsSession.SessionState.Ready, "Synthetic MLS handshake failed");

            var replies = session.HandleMany(RawEnvelope(Request(0xCAFE0001, session.AccountId), id), now);
            Check(replies.Count == 1 && replies[0].PluginId == id && session.LastRefusal == null && session.StorageStatus == "clan-list-no-clans" &&
                replies[0].Payload.SequenceEqual(MagRetailClanCodec.SerializeNoClansResponse(0xCAFE0001)),
                "The player's clan list was not answered with no clans and the echoed request id");
            replies = session.HandleMany(RawEnvelope(Request(7, session.AccountId + 100), id), now);
            Check(replies.Count == 1 && replies[0].Payload.SequenceEqual(MagRetailClanCodec.SerializeNoClansResponse(7)) &&
                session.StorageStatus == $"clan-list-no-clans-other-account={session.AccountId + 100}/session={session.AccountId}",
                "Another account's clan list was not answered with no clans and recorded");
            Check(session.HandleMany(RawEnvelope(Request(8, session.AccountId)[..10], id), now).Count == 0 &&
                session.LastRefusal == "malformed-clan-list-request", "A short clan list request was answered");
            Check(session.HandleMany(RawEnvelope(Request(8, session.AccountId).Concat(new byte[] { 0 }).ToArray(), id), now).Count == 0 &&
                session.LastRefusal == "malformed-clan-list-request", "A long clan list request was answered");
            Check(session.HandleMany(RawEnvelope(Request(9, session.AccountId, 0x05), id), now).Count == 0 &&
                session.LastRefusal == "unhandled-clan-type=05", "An unknown clan type was answered or not reported");

            replies = session.HandleMany(RawEnvelope(Invitations(0xCAFE0002, session.AccountId), id), now);
            Check(replies.Count == 1 && replies[0].PluginId == id && session.LastRefusal == null && session.StorageStatus == "clan-invitations-none" &&
                replies[0].Payload.SequenceEqual(MagRetailClanCodec.SerializeNoInvitationsResponse(0xCAFE0002)),
                "The player's clan invitations were not answered with none and the echoed request id");
            replies = session.HandleMany(RawEnvelope(Invitations(11, session.AccountId + 100), id), now);
            Check(replies.Count == 1 && replies[0].Payload.SequenceEqual(MagRetailClanCodec.SerializeNoInvitationsResponse(11)) &&
                session.StorageStatus == $"clan-invitations-none-other-account={session.AccountId + 100}/session={session.AccountId}",
                "Another account's clan invitations were not answered with none and recorded");
            Check(session.HandleMany(RawEnvelope(Invitations(12, session.AccountId)[..11], id), now).Count == 0 &&
                session.LastRefusal == "malformed-clan-invitations-request", "A short clan invitations request was answered");
            Check(session.HandleMany(RawEnvelope(Invitations(12, session.AccountId).Concat(new byte[] { 0 }).ToArray(), id), now).Count == 0 &&
                session.LastRefusal == "malformed-clan-invitations-request", "A long clan invitations request was answered");

            replies = session.HandleMany(RawEnvelope(loggedLobbyEntry, id), now);
            Check(replies.Count == 1 && replies[0].PluginId == id && session.LastRefusal == null && session.StorageStatus == "clan-14-ack" &&
                replies[0].Payload.SequenceEqual(MagRetailClanCodec.SerializeLobbyEntryAck(2)),
                "The lobby-entry clan request was not acknowledged with the echoed request id");
            Check(session.HandleMany(RawEnvelope(loggedLobbyEntry[..7], id), now).Count == 0 &&
                session.LastRefusal == "malformed-clan-14-request", "A short lobby-entry clan request was answered");
            Check(session.HandleMany(RawEnvelope(loggedLobbyEntry.Concat(new byte[] { 0 }).ToArray(), id), now).Count == 0 &&
                session.LastRefusal == "malformed-clan-14-request", "A long lobby-entry clan request was answered");
        });

        WithApplication(20230, () =>
        {
            var now = DateTime.UtcNow;
            var registry = new MagLoginRegistry();
            var ticket = registry.IssueForAccount("alpha", 1, 1, now);
            var session = new MagMlsSession { CharacterStore = store };
            Check(session.TryBind(new RT_MSG_CLIENT_CONNECT_TCP { AppId = 20230, TargetWorldId = 1, AccessToken = ticket.AccessToken, SessionKey = ticket.SessionKey },
                registry, "synthetic-prototype-clan-channel", now) && session.Accept(now) && session.CompleteTransport(now), "Synthetic prototype MLS setup failed");
            session.HandleMany(PluginEnvelope(new MagHello(), 20230, 0), now);
            session.HandleMany(PluginEnvelope(new MagProtocolInfo { ProtocolVersion = Server.Medius.Program.Settings.MagProtocolVersion }, 20230, 0), now);
            Check(session.State == MagMlsSession.SessionState.Ready, "Synthetic prototype MLS handshake failed");
            Check(session.HandleMany(RawEnvelope(Request(1, session.AccountId), 0), now).Count == 0 && session.LastRefusal == "unknown-or-malformed-type",
                "The prototype answered retail clan traffic");
            Check(session.HandleMany(RawEnvelope(loggedInvitations, 0), now).Count == 0 && session.LastRefusal == "unknown-or-malformed-type" &&
                session.HandleMany(RawEnvelope(loggedLobbyEntry, 0), now).Count == 0 && session.LastRefusal == "unknown-or-malformed-type",
                "The prototype answered retail clan invitations or lobby-entry traffic");
        });
    });

    private static RT_MSG_CLIENT_APP_TO_PLUGIN PluginEnvelope(MagMessage message, int applicationId, byte pluginId) =>
        RawEnvelope(MagMessageCodec.SerializeForApplication(message, applicationId), pluginId);

    private static RT_MSG_CLIENT_APP_TO_PLUGIN RawEnvelope(byte[] payload, byte pluginId)
    {
        using var buffer = new MemoryStream();
        using (var writer = new BinaryWriter(buffer, System.Text.Encoding.UTF8, leaveOpen: true))
        { writer.Write((ushort)payload.Length); writer.Write(pluginId); writer.Write(payload); }
        buffer.Position = 0;
        using var reader = new MessageReader(buffer);
        var envelope = new RT_MSG_CLIENT_APP_TO_PLUGIN(); envelope.Deserialize(reader);
        Check(envelope.IsValid, "Synthetic plugin envelope rejected");
        return envelope;
    }
}
