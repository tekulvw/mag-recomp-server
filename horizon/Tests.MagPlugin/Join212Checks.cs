using System;
using System.Linq;
using System.Text.Json;
using RT.Models.MAG;
using Server.Medius;

// Synthetic 2.12 join-path checks: every value is constructed here.
internal static class Join212Checks
{
    private static void Check(bool condition, string message)
    { if (!condition) throw new Exception(message); }

    private static byte[] Wire(MagMessage message) => MagMessageCodec.SerializeForProtocol(message, 20231, 1793);

    /// <summary>2.12 queue requests reach the lobby as the v1.0 classes; the mode mask names one game type.</summary>
    public static void Requests()
    {
        var join = new MagJoinGame212Request { TransactionId = 0x18, Kind = 1, Value0 = 0x01 };
        for (int i = 0; i < 16; i++) join.RsaWords[i] = 0x11111111u * (uint)(i + 1);
        Check(Mag212LobbyTranslation.TryParseLobbyRequest(Wire(join), 20231, out var parsed) &&
            parsed is MagRetailJoinGameRequest { TransactionId: 0x18, Preference: 1, Value: 0, Value1: 0, ClientType: 0, PartyId: 0 } lobby &&
            lobby.RsaWords.SequenceEqual(join.RsaWords), "Sabotage join not translated");
        // 2.12 game type i is mask bit i; only modes with a v1.0 counterpart map, one at a time.
        foreach (var (mask, gameType) in new[] { (0x01u, 0u), (0x02u, 4u), (0x04u, 1u), (0x10u, 2u), (0x20u, 3u),
            (0x08u, 5u), (0x40u, Mag212LobbyTranslation.UnmappedMode), (0x03u, Mag212LobbyTranslation.UnmappedMode),
            (0x00u, Mag212LobbyTranslation.UnmappedMode), (0x21u, Mag212LobbyTranslation.UnmappedMode), (0x7fu, Mag212LobbyTranslation.UnmappedMode),
            (0x80000000u, Mag212LobbyTranslation.UnmappedMode) })
            Check(Mag212LobbyTranslation.ToLobby(new MagJoinGame212Request { Kind = 1, Value0 = mask }).Value == gameType, $"Mask 0x{mask:x} gave the wrong game type");
        Check(Mag212LobbyTranslation.GameTypes.Count == 7 && Mag212LobbyTranslation.GameTypes.Where(t => t.Confirmed).Select(t => t.Value212).SequenceEqual(new[] { 0, 1, 5 }),
            "Only Sabotage, Escalation and Suppression are confirmed");
        Check(Mag212LobbyTranslation.GameTypes[1] == (1, "GameType_96_Sabotage", "Escalation", 4, true), "2.12 type 1 is not Escalation");
        for (int legacy = 0; legacy <= 5; legacy++)
            Check(Mag212LobbyTranslation.GameTypeFromMask(1u << Mag212LobbyTranslation.GameType212Of(legacy)) == (uint)legacy, "Table not one to one");
        Check(Mag212LobbyTranslation.GameType212Of(4) == 1 && Mag212LobbyTranslation.GameType212Of(5) == 3 &&
            Mag212LobbyTranslation.LobbySlots(0) == 12 && Mag212LobbyTranslation.LobbySlots(3) == 12 && Mag212LobbyTranslation.LobbySlots(4) == 15,
            "Escalation is not lobby type 4 with its own row");

        // The live Escalation queue join: kind=1 mask=0x2 value1=0 clientType=0 partyId=0. It names lobby type 4,
        // which a world without Escalation refuses as a mode it does not serve (as before this mapping).
        var escalation = Mag212LobbyTranslation.ToLobby(new MagJoinGame212Request { TransactionId = 0x21, Kind = 1, Value0 = 0x2, Value1 = 0, ClientType = 0, PartyId = 0 });
        Check(escalation is { Preference: 1, Value: 4, Value1: 0, ClientType: 0, PartyId: 0, TransactionId: 0x21 }, "Mask 0x2 is not Escalation (4)");
        Check(LocalDmeHost.JoinRequestRejection(escalation, true, mode => mode == 0) == "mode_not_current", "A Sabotage world accepted Escalation");
        Check(LocalDmeHost.JoinRequestRejection(escalation, true, mode => mode == 4) == null, "An Escalation world refused the live join");
        // A join by location (kind 2) carries no mask: its value passes through untranslated and the lobby
        // refuses the kind, logging that value.
        foreach (uint location in new[] { 0x2u, 0x1234u })
        {
            var byLocation = Mag212LobbyTranslation.ToLobby(new MagJoinGame212Request { Kind = 2, Value0 = location });
            Check(byLocation is { Preference: 2 } && byLocation.Value == location &&
                LocalDmeHost.JoinRequestRejection(byLocation, true, mode => true) == "preference_unsupported", "A kind 2 join was not refused as such");
        }
        // An unmapped mask is a mode the lobby does not serve: refused, never guessed.
        Check(LocalDmeHost.JoinRequestRejection(Mag212LobbyTranslation.ToLobby(new MagJoinGame212Request { Kind = 1, Value0 = 0x7f }), true, mode => mode == 0) == "mode_not_current",
            "Unmapped mask was admitted");
        Check(LocalDmeHost.JoinRequestRejection(Mag212LobbyTranslation.ToLobby(join), true, mode => mode == 0) == null, "Sabotage join rejected by the lobby rules");

        Check(Mag212LobbyTranslation.TryParseLobbyRequest(Wire(new MagCancelJoin212Request { TransactionId = 3, PartyId = 0 }), 20231, out var cancel) &&
            cancel is MagRetailCancelJoinRequest { TransactionId: 3, PartyId: 0 }, "Cancel not translated");
        Check(Mag212LobbyTranslation.TryParseLobbyRequest(Wire(new MagServerStatus212Request { TransactionId = 9 }), 20231, out var status) &&
            status is MagServerStatusRequest { TransactionId: 9 }, "Status request not translated");
        // Everything else stays with the session handler, and nothing is read for another application.
        Check(!Mag212LobbyTranslation.TryParseLobbyRequest(Wire(new MagKeepAlive()), 20231, out _), "Keepalive taken by the lobby");
        Check(!Mag212LobbyTranslation.TryParseLobbyRequest(new byte[] { 0x02, 0x57, 0, 0 }, 20231, out _), "Unlocks taken by the lobby");
        Check(!Mag212LobbyTranslation.TryParseLobbyRequest(Wire(join), 20230, out _), "Prototype application translated");
        Check(!Mag212LobbyTranslation.TryParseLobbyRequest(Wire(join)[..83], 20231, out _), "Truncated join translated");
    }

    /// <summary>Lobby replies are written in the 2.12 forms: the endpoint as 0x0013, 18 counters in 0x0014,
    /// and an all-zero 0x0264 that echoes only the transaction.</summary>
    public static void Replies()
    {
        var response = new MagRetailJoinGameResponse { TransactionId = 0x19, Result = 0, MediusWorldUid = 7, ConnectionType = 3, AddressType = 1,
            ServerPort = 10073, WorldId = 7, Piuid = 0 };
        System.Text.Encoding.ASCII.GetBytes("192.0.2.10").CopyTo(response.ServerAddress, 0);
        System.Text.Encoding.ASCII.GetBytes("synthetic-token").CopyTo(response.AccessKey, 0);
        byte[] endpoint = Wire(Mag212LobbyTranslation.ToWire(response));
        Check(endpoint.Length == 122 && endpoint[0] == 0x00 && endpoint[1] == 0x13 &&
            MagMessageCodec.TryParseForProtocol(endpoint, 20231, 1793, out var parsedEndpoint) &&
            parsedEndpoint is MagJoinGame212Response { TransactionId: 0x19, Result: 0, MediusWorldUid: 7, ConnectionType: 3, AddressType: 1, ServerPort: 10073, WorldId: 7 } e &&
            e.ServerAddress.SequenceEqual(response.ServerAddress) && e.AccessKey.SequenceEqual(response.AccessKey), "Endpoint not carried");
        // The 2.12 form must equal the v1.0 body after the type: the layouts are the same.
        byte[] legacy = MagMessageCodec.SerializeForApplication(response, 20231);
        Check(legacy.Skip(2).SequenceEqual(endpoint.Skip(2)), "2.12 join response body differs from 1740");
        Check(Wire(Mag212LobbyTranslation.ToWire(new MagRetailJoinGameResponse { TransactionId = 4, Result = 6, Result212 = MagJoinResult212.Full }))[70] == 6, "Result byte moved");

        // v1.0 slots are v1.0 type * 3 + faction; 2.12 slots are 2.12 type * 3 + faction (Acquisition 2, Domination 4, Suppression 5).
        var counts = Enumerable.Range(1, 12).Select(n => (uint)n).ToArray();
        var expected = new uint[18];
        foreach (var (old, type) in new[] { (0, 0), (1, 2), (2, 4), (3, 5) })
            for (int f = 0; f < 3; f++) expected[type * 3 + f] = counts[old * 3 + f];
        var update = Mag212LobbyTranslation.ToWire(new MagRetailJoinGameUpdate { TransactionId = 5, Success = true, QueuedType = 3, QueueSizes = counts });
        Check(update.QueueSizes.SequenceEqual(expected) && update.QueuedType == 5, "Update counters or queued type not in 2.12 order");
        byte[] updateWire = Wire(update);
        Check(updateWire.Length == (70 * 8 + 1 + 8 + 18 * 32 + 7) / 8 && updateWire[0] == 0x00 && updateWire[1] == 0x14 &&
            MagMessageCodec.TryParseForProtocol(updateWire, 20231, 1793, out var parsedUpdate) &&
            parsedUpdate is MagJoinGame212Update { TransactionId: 5, Success: true, QueuedType: 5 } u && u.QueueSizes.SequenceEqual(expected),
            "Update not written in its 18-counter form: " + updateWire.Length);

        // A Sabotage-only world: Sabotage queues open for every faction with its limits; every other mode closed.
        var status = new MagServerStatusResponse { TransactionId = 6, ContractOwners = Enumerable.Repeat((byte)255, 9).ToArray(),
            MinimumPlayers = Enumerable.Repeat(2u, 4).ToArray(), PlayersInGame = counts, ShadowWarScores = counts, QueueSizes = counts };
        for (int f = 0; f < 3; f++) status.QueueEnabled[f] = true;
        byte[] statusWire = Wire(Mag212LobbyTranslation.ToWire(status, 32));
        Check(statusWire[0] == 0x02 && statusWire[1] == 0x64 && MagMessageCodec.TryParseForProtocol(statusWire, 20231, 1793, out var parsedStatus) &&
            parsedStatus is MagServerStatus212Response { TransactionId: 6 } s && s.Counters0.SequenceEqual(expected) && s.Counters1.SequenceEqual(expected) &&
            s.Counters2.SequenceEqual(expected) && s.ContractValues.All(v => v == -1) &&
            s.QueueControls[0].Value == 0 && s.QueueControls[0].Flags.SequenceEqual(new[] { false, true, true, true }) &&
            s.QueueControls.Skip(1).All(c => c.Value == 0 && c.Flags.All(flag => !flag)) &&
            s.Values174.SequenceEqual(new uint[] { 2, 0, 2, 0, 2, 2 }) && s.Values18c.SequenceEqual(new uint[] { 32, 0, 0, 0, 0, 0 }) &&
            s.ControlFlags.All(flag => !flag) && s.Tail.Words0.All(n => n == 0) && s.Tail.Words1.All(n => n == 0) && s.Tail.Value == 0,
            "Status not translated to the 2.12 fields");
        status.QueueEnabled[3 * 3 + 0] = true; // v1.0 Suppression, faction 0 -> 2.12 type 5
        var suppression = Mag212LobbyTranslation.ToWire(status, 8);
        Check(suppression.QueueControls[5].Flags.SequenceEqual(new[] { false, true, false, false }) && suppression.Values18c[5] == 8, "Suppression row not enabled");

        // An Escalation world's lobby arrays carry lobby type 4 in slots 12..14; they go to 2.12 slots 3..5
        // (type 1), its queue control row and minimum/maximum at index 1. Every other row is where it was.
        var wide = Enumerable.Range(1, 15).Select(n => (uint)n).ToArray();
        var wideExpected = (uint[])expected.Clone();
        for (int f = 0; f < 3; f++) wideExpected[3 + f] = wide[12 + f];
        var escalationUpdate = Mag212LobbyTranslation.ToWire(new MagRetailJoinGameUpdate { TransactionId = 7, Success = true, QueuedType = 4, QueueSizes = wide });
        Check(escalationUpdate.QueueSizes.SequenceEqual(wideExpected) && escalationUpdate.QueuedType == 1, "Escalation queue counters not in 2.12 slots 3..5");
        var escalationStatus = new MagServerStatusResponse { TransactionId = 8, ContractOwners = Enumerable.Repeat((byte)255, 9).ToArray(),
            MinimumPlayers = new uint[] { 2, 2, 2, 2, 1 }, PlayersInGame = wide, ShadowWarScores = counts, QueueSizes = wide, QueueEnabled = new bool[15] };
        for (int f = 0; f < 3; f++) escalationStatus.QueueEnabled[12 + f] = true;
        var escalationWire = Mag212LobbyTranslation.ToWire(escalationStatus, 32);
        Check(escalationWire.Counters0.SequenceEqual(wideExpected) && escalationWire.Counters2.SequenceEqual(wideExpected) &&
            escalationWire.Counters1.SequenceEqual(expected) && escalationWire.QueueControls[1].Flags.SequenceEqual(new[] { false, true, true, true }) &&
            escalationWire.QueueControls.Where((_, type) => type != 1).All(c => c.Flags.All(flag => !flag)) &&
            escalationWire.Values174.SequenceEqual(new uint[] { 2, 1, 2, 0, 2, 2 }) && escalationWire.Values18c.SequenceEqual(new uint[] { 0, 32, 0, 0, 0, 0 }),
            "Escalation status rows not in 2.12 slots 3..5 and row 1");
        byte[] escalationBytes = Wire(escalationWire);
        Check(MagMessageCodec.TryParseForProtocol(escalationBytes, 20231, 1793, out var parsedEscalation) &&
            parsedEscalation is MagServerStatus212Response { TransactionId: 8 } p && p.Counters0.SequenceEqual(wideExpected) &&
            p.QueueControls[1].Flags.SequenceEqual(new[] { false, true, true, true }) && p.Values18c[1] == 32, "Escalation status did not round trip");
        // The v1.0 writer keeps its 12 slots: a wider array never reaches a v1.0 session.
        try { MagMessageCodec.SerializeForApplication(escalationStatus, 20231); throw new Exception("A v1.0 status carried Escalation's row"); }
        catch (ArgumentException) { }

        var record = new MagCharacterRecordNotification();
        Check(ReferenceEquals(Mag212LobbyTranslation.ToWire(record), record), "Record notification not passed through");
    }

    /// <summary>A refused 2.12 join carries the client's own code; "full" (6) only when the refusal says so. A
    /// v1.0 session is written the lobby's number, whatever 2.12 would be told.</summary>
    public static void Refusals()
    {
        Check((byte)MagJoinResult212.Failed == 2 && (byte)MagJoinResult212.QueueDisabled == 3 && (byte)MagJoinResult212.FactionNotSupported == 4 &&
            (byte)MagJoinResult212.NotFound == 5 && (byte)MagJoinResult212.Full == 6 && (byte)MagJoinResult212.ContentRequired == 8, "The 2.12 join result list changed");
        foreach (var (result, named, sent) in new (byte, MagJoinResult212?, sbyte)[]
        {
            (0, null, 0), (0, MagJoinResult212.QueueDisabled, 0), // an admission is never turned into a refusal
            (2, null, 2), (4, null, 4),
            (6, null, 2), // the lobby's "not now" is not "full"
            (6, MagJoinResult212.Full, 6), (6, MagJoinResult212.QueueDisabled, 3), (2, MagJoinResult212.QueueDisabled, 3),
            (2, MagJoinResult212.FactionNotSupported, 4), (2, MagJoinResult212.ContentRequired, 8), (24, null, 2)
        })
        {
            var answer = new MagRetailJoinGameResponse { TransactionId = 11, Result = result, Result212 = named };
            Check(unchecked((sbyte)Wire(Mag212LobbyTranslation.ToWire(answer))[70]) == sent, $"Lobby result {result}/{named} was not sent as {sent}");
            // v1.0: the same bytes as an answer that names no 2.12 code.
            byte[] v1 = MagMessageCodec.SerializeForApplication(answer, 20231);
            Check(v1[70] == result && v1.SequenceEqual(MagMessageCodec.SerializeForApplication(new MagRetailJoinGameResponse { TransactionId = 11, Result = result }, 20231)),
                "A 2.12 refusal changed the v1.0 answer");
        }
        // The named reasons a world gives for a join it cannot queue.
        foreach (var reason in new[] { "mode_not_current", "host_not_ready", "faction_matchmaking_disabled" })
            Check(LocalDmeHost.Result212For(reason) == MagJoinResult212.QueueDisabled, reason + " does not say the queue is disabled");
        foreach (var reason in new[] { "preference_unsupported", "party_join_unsupported", "client_type_unsupported", "request_application_mismatch",
            "session_not_ready", "session_expired", "session_without_character", "account_not_allowed", "lobby_disconnected" })
            Check(LocalDmeHost.Result212For(reason) == MagJoinResult212.Failed, reason + " is not the generic refusal");
    }

    /// <summary>configure_match names the protocol only for a 2.12 world; the v1.0 request is unchanged.</summary>
    public static void ConfigureMatch()
    {
        var policy = new MagMatchStartupPolicy(2, 8, new[] { 1, 1 });
        string legacy = JsonSerializer.Serialize(policy.ConfigureRequest("synthetic", 20231));
        Check(legacy == "{\"v\":2,\"request_id\":\"synthetic\",\"op\":\"configure_match\",\"application_id\":20231,\"minimum_players\":2,\"maximum_players\":8,\"minimum_players_per_team\":[1,1]}",
            "Legacy configure_match changed: " + legacy);
        Check(JsonSerializer.Serialize(policy.ConfigureRequest("synthetic", 20231, null)) == legacy, "Null protocol changed the request");
        using var v212 = JsonDocument.Parse(JsonSerializer.Serialize(policy.ConfigureRequest("synthetic", 20231, 1793)));
        Check(v212.RootElement.GetProperty("protocol").GetUInt32() == 1793 && v212.RootElement.GetProperty("application_id").GetInt32() == 20231 &&
            v212.RootElement.GetProperty("op").GetString() == "configure_match" && v212.RootElement.EnumerateObject().Count() == 8, "2.12 configure_match lacks its protocol");
        Check(Server.Dme.Program.RetailGameplayProtocol == 1740, "DME greeting no longer defaults to 1740");
    }
}
