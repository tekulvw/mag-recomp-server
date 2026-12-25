using System.Text;
using RT.Models;
using RT.Models.MAG;
using Server.Common.Stream;
using Server.Medius;

// Invented accounts, request IDs and ticket bytes built in memory; no captures or game data.
internal static class Mls212PostLoginChecks
{
    private static void Check(bool condition, string message)
    { if (!condition) throw new Exception(message); }

    internal static RT_MSG_CLIENT_APP_TO_PLUGIN Envelope(byte[] payload, byte pluginId)
    {
        using var stream = new MemoryStream();
        using (var writer = new BinaryWriter(stream, Encoding.UTF8, leaveOpen: true))
        { writer.Write((ushort)payload.Length); writer.Write(pluginId); writer.Write(payload); }
        stream.Position = 0;
        using var reader = new MessageReader(stream);
        var envelope = new RT_MSG_CLIENT_APP_TO_PLUGIN(); envelope.Deserialize(reader);
        Check(envelope.IsValid, "Synthetic RT envelope rejected");
        return envelope;
    }

    private static MagRetailNpAuthenticateRequest DevelopmentSignIn(string name, int transaction)
    {
        var request = new MagRetailNpAuthenticateRequest { FullTicketSize = (ushort)name.Length, TicketChunkSize = (ushort)name.Length,
            LastMessage = true, TransactionId = transaction };
        Encoding.ASCII.GetBytes(name).CopyTo(request.TicketChunk, 0);
        return request;
    }

    internal static T WithProfile<T>(int application, uint protocol, Func<T> action)
    {
        var settings = Server.Medius.Program.Settings;
        int oldApp = settings.MagApplicationId; uint oldProtocol = settings.MagProtocolVersion;
        try { settings.MagApplicationId = application; settings.MagProtocolVersion = protocol; return action(); }
        finally { settings.MagApplicationId = oldApp; settings.MagProtocolVersion = oldProtocol; }
    }

    internal static MagMlsSession Ready(MagLoginRegistry registry, string account, string channel, DateTime now, bool development = true)
    {
        var ticket = registry.IssueForAccount(account, 7, 1, now);
        var session = new MagMlsSession { DevelopmentAuthEnabled = development };
        Check(session.TryBind(new RT_MSG_CLIENT_CONNECT_TCP { AppId = 20231, TargetWorldId = 1, AccessToken = ticket.AccessToken, SessionKey = ticket.SessionKey },
            registry, channel, now) && session.Accept(now) && session.CompleteTransport(now), "Synthetic MLS bind failed");
        return session;
    }

    /// <summary>
    /// The 1793 MLS sequence after login: 0001, 0002, the repeated 0036 sign-in answered with 0037,
    /// then 01FD clan list, events and invitation queries answered with the 1740 "none" semantics.
    /// </summary>
    public static void Sequence() => WithProfile(20231, 1793, () =>
    {
        var now = DateTime.UtcNow;
        var registry = new MagLoginRegistry();
        var mls = Ready(registry, "synthetic212", "synthetic-212-mls", now);
        IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> Send(byte[] payload, byte plugin = 1) => mls.HandleMany(Envelope(payload, plugin), now);
        byte[] Wire(MagMessage message) => MagMessageCodec.SerializeForProtocol(message, 20231, 1793);

        var protocol = Send(Wire(new MagHello()), 0).Single();
        Check(protocol.PluginId == 1 && protocol.Payload.SequenceEqual(Convert.FromHexString("00020000070100000000")), "1793 MLS protocol reply changed");
        Check(Send(Wire(new MagProtocolInfo { ProtocolVersion = 1793 })).Count == 0 && mls.State == MagMlsSession.SessionState.Ready, "1793 MLS not ready");

        // Before Ready nothing is answered; once Ready the bound account's sign-in is accepted.
        var signIn = Wire(DevelopmentSignIn("Synthetic212", 0x01020304));
        Check(signIn[0] == 0x00 && signIn[1] == 0x36, "Synthetic sign-in not on wire 0x0036");
        var accepted = Send(signIn).Single();
        Check(accepted.PluginId == 1 && accepted.Payload[0] == 0x00 && accepted.Payload[1] == 0x37 &&
            MagMessageCodec.TryParseForProtocol(accepted.Payload, 20231, 1793, out var reply) &&
            reply is MagRetailNpAuthenticateResponse { Success: true, TransactionId: 0x01020304 } && mls.StorageStatus == "np-auth-bound-account",
            "1793 MLS sign-in was not answered with 0x0037 success: " + mls.StorageStatus);
        Check(mls.SignIns212 == 1, "An accepted sign-in was not counted");
        // The same reply a 1793 MAS sends for the same request.
        var masReply = MagMessageCodec.SerializeForProtocol(new MagRetailNpAuthenticateResponse { TransactionId = 0x01020304, Success = true }, 20231, 1793);
        Check(accepted.Payload.SequenceEqual(masReply), "MLS sign-in reply differs from the MAS reply");

        // Clan list (02), events (15) and invitations (0E), each echoing its request id.
        var list = Send(Convert.FromHexString("01fd02443322110700000000")[..11]).Single();
        Check(list.PluginId == 1 && list.Payload.SequenceEqual(Convert.FromHexString("01fd02443322110900000001")) &&
            mls.StorageStatus == "clan-list-no-clans", "1793 clan list not answered: " + mls.StorageStatus);
        var events = Send(Convert.FromHexString("01fd1555667788")).Count;
        Check(events == 0 && mls.LastRefusal == "malformed-clan212-type=15", "Truncated SetEvents accepted");
        var events2 = Send(Convert.FromHexString("01fd155566778801")).Single();
        Check(events2.Payload.SequenceEqual(Convert.FromHexString("01fd155566778800000000")) && mls.StorageStatus == "clan-15-ack/enabled=0x01",
            "1793 clan SetEvents not acknowledged");
        var invitations = Send(Convert.FromHexString("01fd0e99aabbcc0007000000")).Single();
        Check(invitations.Payload.SequenceEqual(Convert.FromHexString("01fd0e99aabbcc0900000001")) && mls.StorageStatus == "clan-invitations-none",
            "1793 clan invitations not answered: " + mls.StorageStatus);
        var other = Send(Convert.FromHexString("01fd0e99aabbcc0063000000")).Single();
        Check(other.Payload.SequenceEqual(Convert.FromHexString("01fd0e99aabbcc0900000001")) &&
            mls.StorageStatus == "clan-invitations-none-other-account=99/session=7", "Other-account invitations not answered as none");
        Check(Send(Convert.FromHexString("01fd7f00000000")).Count == 0 && mls.LastRefusal == "unhandled-clan212-type=7f",
            "Unknown 1793 clan subtype was answered");
        // The 1740 outer stays refused under 1793.
        Check(Send(Convert.FromHexString("01fc020100000007000000")).Count == 0 && mls.LastRefusal == "unknown-or-malformed-type",
            "1793 accepted the 1740 clan outer");

        // Keepalive and logout continue.
        Check(Send(Wire(new MagKeepAlive())).Single().Payload.SequenceEqual(Wire(new MagKeepAlive())), "1793 keepalive changed");
        Check(MagMessageCodec.TryParseForProtocol(Send(Wire(new MagRetailAccountLogoutRequest { TransactionId = 9 })).Single().Payload, 20231, 1793, out var logout) &&
            logout is MagRetailAccountLogoutResponse { Success: true }, "1793 logout changed");
        Check(mls.PayloadHead(signIn) == "redacted(credential)" && mls.PayloadHead(Wire(new MagRetailAccountLoginRequest { AccountName = "x" })) == "redacted(credential)" &&
            mls.PayloadHead(new byte[] { 0x00, 0x03 }) == "0003", "1793 credential head not redacted");
        registry.Release("synthetic-212-mls");
        return 0;
    });

    /// <summary>Refusals still answer with the success bit clear, and nothing changes before Ready or under 1740.</summary>
    public static void Refusals()
    {
        WithProfile(20231, 1793, () =>
    {
        var now = DateTime.UtcNow;
        var registry = new MagLoginRegistry();
        byte[] Wire(MagMessage message) => MagMessageCodec.SerializeForProtocol(message, 20231, 1793);
        MagMlsSession Handshake(MagMlsSession session)
        {
            session.HandleMany(Envelope(Wire(new MagHello()), 0), now);
            session.HandleMany(Envelope(Wire(new MagProtocolInfo { ProtocolVersion = 1793 }), 1), now);
            Check(session.State == MagMlsSession.SessionState.Ready, "Handshake failed");
            return session;
        }
        bool Refused(MagMlsSession session, MagMessage request, string status)
        {
            var replies = session.HandleMany(Envelope(Wire(request), 1), now);
            return replies.Count == 1 && MagMessageCodec.TryParseForProtocol(replies[0].Payload, 20231, 1793, out var reply) &&
                reply is MagRetailNpAuthenticateResponse { Success: false } && session.StorageStatus == status;
        }
        var bound = Handshake(Ready(registry, "synthetic212", "c1", now));
        Check(Refused(bound, DevelopmentSignIn("someoneelse", 1), "np-auth-other-account"), "Another account's sign-in accepted on MLS");
        Check(Refused(bound, DevelopmentSignIn("x", 2), "np-auth-refused"), "Invalid development name accepted on MLS");
        Check(bound.SignIns212 == 0, "A refused sign-in was counted");
        var withRsa = DevelopmentSignIn("synthetic212", 3); withRsa.RsaWords[0] = 1;
        Check(Refused(bound, withRsa, "np-auth-refused"), "Nonzero RSA development sign-in accepted on MLS");
        var partial = DevelopmentSignIn("synthetic212", 4); partial.LastMessage = false;
        Check(bound.HandleMany(Envelope(Wire(partial), 1), now).Count == 0 && bound.StorageStatus == "np-auth-pending", "Partial chunk answered");
        var noDevelopment = Handshake(Ready(registry, "synthetic213", "c2", now, development: false));
        Check(Refused(noDevelopment, DevelopmentSignIn("synthetic213", 5), "np-auth-refused"), "Sign-in accepted without an auth policy");

        // Before Ready the sign-in and clan queries are not answered.
        var early = Ready(registry, "synthetic214", "c3", now);
        Check(early.HandleMany(Envelope(Wire(DevelopmentSignIn("synthetic214", 6)), 0), now).Count == 0, "Sign-in answered before Ready");
        Check(early.HandleMany(Envelope(Convert.FromHexString("01fd0244332211ddccbbaa"), 0), now).Count == 0 &&
            early.LastRefusal == "clan212-type=02-before-ready", "Clan answered before Ready");
        return 0;
    });
        WithProfile(20231, 1740, () =>
    {
        // The 1740 session ignores an NP sign-in on MLS and keeps its 01FC clan answers byte for byte.
        var now = DateTime.UtcNow;
        var registry = new MagLoginRegistry();
        var mls = Ready(registry, "synthetic212", "c4", now);
        mls.HandleMany(Envelope(MagMessageCodec.SerializeForApplication(new MagHello(), 20231), 0), now);
        mls.HandleMany(Envelope(MagMessageCodec.SerializeForApplication(new MagProtocolInfo { ProtocolVersion = 1740 }, 20231), 1), now);
        Check(mls.State == MagMlsSession.SessionState.Ready, "1740 handshake failed");
        Check(mls.HandleMany(Envelope(MagMessageCodec.SerializeForApplication(DevelopmentSignIn("synthetic212", 1), 20231), 1), now).Count == 0,
            "1740 MLS began answering an NP sign-in");
        Check(mls.HandleMany(Envelope(Convert.FromHexString("01fc0244332211ddccbbaa"), 1), now).Single().Payload
            .SequenceEqual(MagRetailClanCodec.SerializeNoClansResponse(0x11223344)), "1740 clan list changed");
        Check(mls.HandleMany(Envelope(Convert.FromHexString("01fd0244332211ddccbbaa"), 1), now).Count == 0, "1740 accepted the 1793 clan outer");
        return 0;
    });
    }

    /// <summary>Wallet, server status and unlocks, which the 1793 client sends right after its MLS sign-in.</summary>
    public static void PostSignIn()
    {
        // Wallet codec: a success bit, then 23 unaligned 32-bit values only when it is set.
        byte[] empty = MagWallet212Codec.SerializeRetrieveResponse(true, new uint[23], 20231, 1793);
        Check(empty.Length == 95 && empty[0] == 0x02 && empty[1] == 0x7a && empty[2] == 0x80 && empty.Skip(3).All(b => b == 0),
            "Empty wallet bytes: " + Convert.ToHexString(empty));
        Check(MagWallet212Codec.SerializeRetrieveResponse(false, null, 20231, 1793).SequenceEqual(Convert.FromHexString("027a00")), "Failed wallet bytes");
        var values = Enumerable.Range(1, 23).Select(i => (uint)(0x01010101 * i)).ToArray();
        byte[] full = MagWallet212Codec.SerializeRetrieveResponse(true, values, 20231, 1793);
        Check(full.AsSpan(2, 6).SequenceEqual(Convert.FromHexString("808080808101")),
            "Wallet values are not unaligned after the success bit: " + Convert.ToHexString(full));
        Check(MagWallet212Codec.TryParseRetrieveResponse(full, 20231, 1793, out bool ok, out var back) && ok && back.SequenceEqual(values),
            "Wallet response did not round-trip");
        Check(!MagWallet212Codec.TryParseRetrieveResponse(full[..^1], 20231, 1793, out _, out _) &&
            !MagWallet212Codec.TryParseRetrieveResponse(full.Append((byte)0).ToArray(), 20231, 1793, out _, out _) &&
            !MagWallet212Codec.TryParseRetrieveResponse(full, 20231, 1740, out _, out _), "Wallet response bounds or profile not enforced");
        try { MagWallet212Codec.SerializeRetrieveResponse(true, new uint[22], 20231, 1793); throw new Exception("Short wallet accepted"); }
        catch (ArgumentException) { }
        try { MagWallet212Codec.SerializeRetrieveResponse(true, new uint[23], 20231, 1740); throw new Exception("1740 wallet accepted"); }
        catch (ArgumentException) { }
        Check(MagWallet212Codec.IsRetrieveRequest(new byte[] {0x02, 0x79}, 20231, 1793) &&
            !MagWallet212Codec.IsRetrieveRequest(new byte[] {0x02, 0x79, 0x00}, 20231, 1793) &&
            !MagWallet212Codec.IsRetrieveRequest(new byte[] {0x02, 0x79}, 20231, 1740), "Wallet request shape not strict");

        WithProfile(20231, 1793, () =>
        {
            var now = DateTime.UtcNow;
            var registry = new MagLoginRegistry();
            var mls = Ready(registry, "synthetic212", "synthetic-212-post", now);
            IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> Send(byte[] payload, byte plugin = 1) => mls.HandleMany(Envelope(payload, plugin), now);
            byte[] Wire(MagMessage message) => MagMessageCodec.SerializeForProtocol(message, 20231, 1793);
            // Before Ready none of these is answered.
            Check(Send(new byte[] {0x02, 0x79}, 0).Count == 0 && mls.LastRefusal == "wallet-before-ready", "Wallet answered before Ready");
            Send(Wire(new MagHello()), 0);
            Send(Wire(new MagProtocolInfo { ProtocolVersion = 1793 }));
            Check(mls.State == MagMlsSession.SessionState.Ready, "1793 MLS not ready");

            var wallet = Send(new byte[] {0x02, 0x79}).Single();
            Check(wallet.PluginId == 1 && wallet.Payload.SequenceEqual(empty) && mls.StorageStatus == "wallet-empty" && mls.LastRefusal == null,
                "Wallet request not answered with an empty wallet");
            Check(Send(new byte[] {0x02, 0x79, 0x00}).Count == 0 && mls.LastRefusal == "malformed-wallet-request", "Malformed wallet request answered");

            var statusRequest = new byte[70]; statusRequest[0] = 0x02; statusRequest[1] = 0x63;
            statusRequest[67] = 0x1b; statusRequest[68] = 0x2a; statusRequest[69] = 0x3c;
            var status = Send(statusRequest).Single();
            Check(status.PluginId == 1 && status.Payload[0] == 0x02 && status.Payload[1] == 0x64 &&
                MagMessageCodec.TryParseForProtocol(status.Payload, 20231, 1793, out var statusReply) &&
                statusReply is MagServerStatus212Response { TransactionId: 0x001b2a3c } emptyStatus &&
                emptyStatus.Counters0.All(v => v == 0) && emptyStatus.QueueControls.All(c => c.Value == 0 && c.Flags.All(f => !f)) &&
                mls.StorageStatus == "server-status-empty-no-lobby", "Server status not answered with an empty 0x0264: " + mls.StorageStatus);
            Check(Send(statusRequest[..69]).Count == 0 && mls.LastRefusal == "malformed-server-status-request", "Truncated status answered");

            byte[] tail = Enumerable.Repeat((byte)0x5a, MagUnlocks212Codec.IdentityTailBytes).ToArray(); // Synthetic identity.
            var unlocks = MagUnlocks212Codec.Serialize(new[] { 0, 1, 2, 3, 4 }, false, Array.Empty<int>(), tail);
            Check(Send(unlocks).Count == 0 && mls.LastRefusal == null && mls.StorageStatus == "unlocks-received-no-reply/owned=5/title=0/all-products-owned",
                "Unlocks not recorded: " + mls.StorageStatus + "/" + mls.LastRefusal);
            Check(mls.PayloadHead(unlocks) == "redacted(identity)" && !mls.StorageStatus.Contains("5a"), "Unlocks bytes reach the log");
            Check(Send(unlocks[..60]).Count == 0 && mls.LastRefusal == null && mls.StorageStatus == "unlocks-unreadable-no-reply/bytes=60/reason=tail-not-52/owned-count=5/all-products-owned",
                "Unreadable unlocks not taken: " + mls.StorageStatus);
            registry.Release("synthetic-212-post");
            return 0;
        });
        WithProfile(20231, 1740, () =>
        {
            // 1740 has none of these messages: the same bytes stay unanswered.
            var now = DateTime.UtcNow;
            var registry = new MagLoginRegistry();
            var mls = Ready(registry, "synthetic212", "synthetic-1740-post", now);
            mls.HandleMany(Envelope(MagMessageCodec.SerializeForApplication(new MagHello(), 20231), 0), now);
            mls.HandleMany(Envelope(MagMessageCodec.SerializeForApplication(new MagProtocolInfo { ProtocolVersion = 1740 }, 20231), 1), now);
            Check(mls.HandleMany(Envelope(new byte[] {0x02, 0x79}, 1), now).Count == 0, "1740 answered a wallet request");
            var status1740 = new byte[70]; status1740[0] = 0x02; status1740[1] = 0x63;
            Check(mls.HandleMany(Envelope(status1740, 1), now).Count == 0, "1740 answered the 1793 status ID");
            registry.Release("synthetic-1740-post");
            return 0;
        });
    }

    /// <summary>Without a gameplay lobby a 1793 join is refused at once (0x0013, result 3: queue disabled) and a cancel is taken silently.</summary>
    public static void QueueRefusal()
    {
        WithProfile(20231, 1793, () =>
        {
            var now = DateTime.UtcNow;
            var registry = new MagLoginRegistry();
            var mls = Ready(registry, "synthetic212", "synthetic-212-queue", now);
            IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> Send(byte[] payload, byte plugin = 1) => mls.HandleMany(Envelope(payload, plugin), now);
            byte[] Wire(MagMessage message) => MagMessageCodec.SerializeForProtocol(message, 20231, 1793);
            var join = new MagJoinGame212Request { TransactionId = 0x0a0b0c0d, Kind = 1, Value0 = 0x7f, Value1 = 3, ClientType = 2, PartyId = 0 };
            for (int i = 0; i < 16; i++) join.RsaWords[i] = 0x01020304u * (uint)(i + 1); // The client fills these on a join.
            byte[] joinWire = Wire(join);
            Check(joinWire.Length == 84 && joinWire[0] == 0x00 && joinWire[1] == 0x12, "Synthetic join shape: " + joinWire.Length);
            Check(Send(joinWire, 0).Count == 0 && mls.LastRefusal == "queue-join-before-ready", "Join answered before Ready");
            Send(Wire(new MagHello()), 0);
            Send(Wire(new MagProtocolInfo { ProtocolVersion = 1793 }));

            var reply = Send(joinWire).Single();
            Check(reply.PluginId == 1 && reply.Payload.Length == 122 && reply.Payload[0] == 0x00 && reply.Payload[1] == 0x13 &&
                MagMessageCodec.TryParseForProtocol(reply.Payload, 20231, 1793, out var parsed) &&
                parsed is MagJoinGame212Response { TransactionId: 0x0a0b0c0d, Result: 3, MediusWorldUid: 0, ServerPort: 0, WorldId: 0 } refused &&
                refused.ServerAddress.All(b => b == 0) && refused.AccessKey.All(b => b == 0) &&
                mls.StorageStatus == "queue-join-refused-no-lobby/kind=1/mask=0x7f/party=0", "Join not refused with 0x0013 result 3: " + mls.StorageStatus);
            join.Kind = 2;
            Check(Send(Wire(join)).Single().Payload[70] == 2, "A join by location without a lobby is not the generic refusal");
            Check(Send(joinWire[..83]).Count == 0 && mls.LastRefusal == "malformed-queue-join", "Truncated join answered");

            byte[] cancelWire = Wire(new MagCancelJoin212Request { TransactionId = 5, PartyId = 0 });
            Check(cancelWire.Length == 74, "Synthetic cancel shape");
            Check(Send(cancelWire).Count == 0 && mls.LastRefusal == null && mls.StorageStatus == "queue-cancel-nothing-queued/party=0",
                "Cancel not taken: " + mls.StorageStatus + "/" + mls.LastRefusal);
            Check(Send(cancelWire[..73]).Count == 0 && mls.LastRefusal == "malformed-queue-cancel", "Truncated cancel accepted");
            // The session keeps answering afterwards.
            Check(Send(new byte[] {0x02, 0x79}).Count == 1, "Session stopped answering after the queue refusal");
            registry.Release("synthetic-212-queue");
            return 0;
        });
        WithProfile(20231, 1740, () =>
        {
            // Without a lobby, 1740 MLS still leaves a join to the gameplay path: no session answer.
            var now = DateTime.UtcNow;
            var registry = new MagLoginRegistry();
            var mls = Ready(registry, "synthetic212", "synthetic-1740-queue", now);
            mls.HandleMany(Envelope(MagMessageCodec.SerializeForApplication(new MagHello(), 20231), 0), now);
            mls.HandleMany(Envelope(MagMessageCodec.SerializeForApplication(new MagProtocolInfo { ProtocolVersion = 1740 }, 20231), 1), now);
            var legacyJoin = MagMessageCodec.SerializeForApplication(new MagRetailJoinGameRequest { TransactionId = 1, Preference = 1 }, 20231);
            Check(mls.HandleMany(Envelope(legacyJoin, 1), now).Count == 0, "1740 MLS session began answering joins");
            registry.Release("synthetic-1740-queue");
            return 0;
        });
    }
}
