using System.Text;
using RT.Models;
using RT.Models.MAG;
using Server.Common.Stream;
using Server.Medius;

// Invented accounts and values built in memory; no captures or game data.
internal static class Ids212PostLoginChecks
{
    private static void Check(bool condition, string message)
    { if (!condition) throw new Exception(message); }

    private sealed class SyntheticCommitter : ICharacterStoreCommitter
    { public void WriteAtomically(string path, byte[] contents) => File.WriteAllBytes(path, contents); }

    private static RT_MSG_CLIENT_APP_TO_PLUGIN Envelope(byte[] payload, byte pluginId)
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

    // Armory, player-card, nominations and respec messages keep their 1740 bodies under new 1793 IDs.
    public static void WireIds()
    {
        var rows = new (MagMessage Message, ushort Legacy, ushort Wire)[] {
            (new MagLoadoutUpdateRequest {LoadoutIndex = 2}, 0x021f, 0x0231), (new MagLoadoutUpdateResponse {Success = true}, 0x0220, 0x0232),
            (new MagRetailLoadoutDeleteRequest {LoadoutIndex = 3}, 0x0221, 0x0233), (new MagRetailLoadoutDeleteResponse {Success = true}, 0x0222, 0x0234),
            (new MagRetailPlayerGameInfoRequest {AccountId = 0x01020304}, 0x022b, 0x023f),
            (new MagRetailPlayerOnlineRequest {AccountId = 0x01020304}, 0x022d, 0x0241),
            (new MagRetailPlayerOnlineResponse {AccountId = 0x01020304, Online = true}, 0x022e, 0x0242),
            (new MagRetailNominationsUpdate {Nominations = 5}, 0x0243, 0x025b),
            (new MagRetailSkillRespecRequest(), 0x0254, 0x026c), (new MagRetailSkillRespecResponse {Success = false}, 0x0255, 0x026d)
        };
        foreach (var row in rows)
        {
            byte[] wire = MagMessageCodec.SerializeForProtocol(row.Message, 20231, 1793);
            byte[] legacy = MagMessageCodec.SerializeForApplication(row.Message, 20231);
            string name = row.Message.GetType().Name;
            Check(wire[0] == row.Wire >> 8 && wire[1] == (byte)row.Wire, "Wrong 1793 ID for " + name);
            Check(legacy[0] == row.Legacy >> 8 && legacy[1] == (byte)row.Legacy, "1740 ID changed for " + name);
            Check(wire.AsSpan(2).SequenceEqual(legacy.AsSpan(2)), "1793 body differs for " + name);
            Check(MagMessageCodec.TryParseForProtocol(wire, 20231, 1793, out var parsed) && parsed.GetType() == row.Message.GetType(),
                "1793 body did not parse for " + name);
            // The old ID is not a 1793 message.
            Check(!MagMessageCodec.TryParseForProtocol(legacy, 20231, 1793, out var stale) || stale.GetType() != row.Message.GetType(),
                "1793 accepted the 1740 ID for " + name);
        }

        // The 1793 game-info reply has three trailing bytes; "not in a game" sends all three as 0xFF.
        var notInGame = MagRetailPlayerGameInfoResponse.NotInGame(0x01020304);
        byte[] wire212 = MagMessageCodec.SerializeForProtocol(notInGame, 20231, 1793);
        byte[] wire1740 = MagMessageCodec.SerializeForApplication(notInGame, 20231);
        Check(wire212.SequenceEqual(Convert.FromHexString("0240" + "01020304" + "00000000" + "0000" + "00" + "ffffff")),
            "1793 not-in-game reply bytes: " + Convert.ToHexString(wire212));
        Check(wire1740.SequenceEqual(Convert.FromHexString("022c" + "01020304" + "00000000" + "0000" + "00" + "ffff")),
            "1740 not-in-game reply changed: " + Convert.ToHexString(wire1740));
        var inGame = new MagRetailPlayerGameInfoResponse {AccountId = 7, GameId = 9, LevelName = "L", GameType = 2,
            TrailingValue1 = 0x11, TrailingValue2 = 0x22, TrailingValue3 = 0x33};
        Check(MagMessageCodec.TryParseForProtocol(MagMessageCodec.SerializeForProtocol(inGame, 20231, 1793), 20231, 1793, out var info) &&
            info is MagRetailPlayerGameInfoResponse {TrailingValue1: 0x11, TrailingValue2: 0x22, TrailingValue3: 0x33, LevelName: "L"},
            "1793 game-info reply did not round-trip");
        Check(!MagMessageCodec.TryParseForProtocol(wire212[..^1], 20231, 1793, out _), "1793 game-info reply without its third byte accepted");
    }

    // Through a 1793 MLS session: each request reaches its existing handler and is answered under its 1793 ID.
    public static void Session()
    {
        var settings = Server.Medius.Program.Settings;
        int oldApp = settings.MagApplicationId; uint oldProtocol = settings.MagProtocolVersion;
        string directory = Path.Combine(Path.GetTempPath(), "mag-ids212-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(directory);
        try
        {
            settings.MagApplicationId = 20231; settings.MagProtocolVersion = 1793;
            var now = DateTime.UtcNow;
            var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new SyntheticCommitter());
            Check(store.CreateForAccount(new MagCreateCharacterRequest {AccountName = "synthetic212", Faction = 1, UniverseId = 26}, "synthetic212").Result
                == MagNetResult.Success, "Synthetic character create failed");
            var character = store.ReadForAccount("synthetic212").Single();
            var registry = new MagLoginRegistry();
            var ticket = registry.IssueForAccount("synthetic212", character.Id, 1, now);
            var mls = new MagMlsSession {CharacterStore = store};
            Check(mls.TryBind(new RT_MSG_CLIENT_CONNECT_TCP {AppId = 20231, TargetWorldId = 1, AccessToken = ticket.AccessToken, SessionKey = ticket.SessionKey},
                registry, "synthetic-ids-212", now) && mls.Accept(now) && mls.CompleteTransport(now), "Synthetic MLS bind failed");
            byte[] Wire(MagMessage message) => MagMessageCodec.SerializeForProtocol(message, 20231, 1793);
            mls.HandleMany(Envelope(Wire(new MagHello()), 0), now);
            mls.HandleMany(Envelope(Wire(new MagProtocolInfo {ProtocolVersion = 1793}), 1), now);
            Check(mls.State == MagMlsSession.SessionState.Ready, "1793 MLS not ready");
            MagMessage Answer(MagMessage request, ushort id)
            {
                var reply = mls.HandleMany(Envelope(Wire(request), 1), now).Single();
                bool ok = MagMessageCodec.TryParseForProtocol(reply.Payload, 20231, 1793, out var parsed);
                Check(ok && reply.PluginId == 1 && reply.Payload[0] == id >> 8 && reply.Payload[1] == (byte)id, $"No 0x{id:x4} reply to {request.GetType().Name}");
                return parsed;
            }

            Check(Answer(new MagRetailPlayerOnlineRequest {AccountId = character.Id}, 0x0242) is MagRetailPlayerOnlineResponse {Online: true},
                "Own account not online");
            Check(Answer(new MagRetailPlayerGameInfoRequest {AccountId = 99}, 0x0240) is MagRetailPlayerGameInfoResponse
                {AccountId: 99, TrailingValue1: 0xff, TrailingValue2: 0xff, TrailingValue3: 0xff}, "Game-info not answered as not in a game");
            Check(Answer(new MagLoadoutUpdateRequest {LoadoutIndex = 1}, 0x0232) is MagLoadoutUpdateResponse, "Loadout save not answered");
            // Without a gameplay lobby the layout capability is absent: a refusal, as under 1740.
            Check(Answer(new MagRetailLoadoutDeleteRequest {LoadoutIndex = 1}, 0x0234) is MagRetailLoadoutDeleteResponse {Success: false} &&
                mls.StorageStatus == "loadout-layout-capability-unavailable", "Loadout delete not refused");
            // The bootstrap profile loads no skill catalog: respec is a bare refusal bit.
            Check(Answer(new MagRetailSkillRespecRequest(), 0x026d) is MagRetailSkillRespecResponse {Success: false} &&
                mls.StorageStatus == "skill-catalog-unavailable", "Respec not refused: " + mls.StorageStatus);
            // A 2.12 client sends a choice only when it differs from the record it holds, and only a new
            // record changes that one. Untick, tick and untick must each come back.
            foreach (byte bits in new byte[] {3, 0, 1, 1, 0})
                Check(Answer(new MagRetailNominationsUpdate {Nominations = bits}, 0x0267) is MagCharacterRecordNotification {Record: var held} &&
                    held.LeadershipNominations == bits && held.AccountId == character.Id && held.Name == character.ToRecord().Name &&
                    store.ReadForAccount("synthetic212").Single().Leadership?.Nominations == bits,
                    "Saved nominations not returned: " + mls.StorageStatus);
            // Refused bits change nothing, so the client's record is still right.
            Check(mls.HandleMany(Envelope(Wire(new MagRetailNominationsUpdate {Nominations = 9}), 1), now).Count == 0 &&
                store.ReadForAccount("synthetic212").Single().Leadership?.Nominations == 0, "Refused nominations answered: " + mls.StorageStatus);
            registry.Release("synthetic-ids-212");
        }
        finally
        {
            settings.MagApplicationId = oldApp; settings.MagProtocolVersion = oldProtocol;
            Directory.Delete(directory, true);
        }
    }
}
