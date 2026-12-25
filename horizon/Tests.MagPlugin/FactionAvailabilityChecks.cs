using System.Text;
using RT.Models;
using RT.Models.MAG;
using Server.Common.Stream;
using Server.Medius;

// MagAllowedFactions drives the MAPS hello faction mask (the client's SELECT PMC list) and refuses
// character creation for any other faction. Every account, name and setting here is synthetic.
internal static class FactionAvailabilityChecks
{
    private static void Check(bool condition, string message)
    { if (!condition) throw new Exception(message); }

    private sealed class SyntheticCommitter : ICharacterStoreCommitter
    { public void WriteAtomically(string path, byte[] contents) => File.WriteAllBytes(path, contents); }

    public static void Mask()
    {
        Check(MagFactionAvailability.Mask(null) == 7, "Unset factions must keep the all-factions mask 7");
        Check(MagFactionAvailability.Mask(new[] { 0, 2 }) == 5, "Valor and S.V.E.R. must be mask 5");
        Check(MagFactionAvailability.Mask(new[] { 0 }) == 1, "Valor alone must be mask 1");
        Check(MagFactionAvailability.Mask(new[] { 0, 1, 2 }) == 7, "All three factions must be mask 7");
        Check(MagFactionAvailability.Mask(new[] { 2, 0 }) == 5, "Order must not change the mask");
        foreach (var invalid in new[] { new int[0], new[] { 3 }, new[] { -1 }, new[] { 0, 0 } })
        {
            bool threw = false;
            try { MagFactionAvailability.Mask(invalid); } catch (ArgumentException) { threw = true; }
            Check(threw, "Invalid factions [" + string.Join(",", invalid) + "] were accepted");
        }
        Check(MagFactionAvailability.Allows(new[] { 0, 2 }, 0) && !MagFactionAvailability.Allows(new[] { 0, 2 }, 1) &&
            MagFactionAvailability.Allows(new[] { 0, 2 }, 2) && !MagFactionAvailability.Allows(new[] { 0, 2 }, 255),
            "Allows must follow the mask");
        Check(MagFactionAvailability.Allows(null, 1) && !MagFactionAvailability.Allows(null, 3), "Unset allows exactly the three factions");
        var options = new LocalDmeHostOptions(20231, 0, 1, 8, null, new[] { 2, 0 }, System.Net.IPAddress.Parse("192.0.2.1"), 10079);
        Check(MagFactionAvailability.Mask(options.AllowedFactions.ToArray()) == MagFactionAvailability.Mask(new[] { 0, 2 }),
            "Matchmaking options must read factions as the hello mask does");
    }

    private static uint BitsAt(byte[] bytes, int bit, int count)
    {
        uint value = 0;
        for (int i = 0; i < count; i++, bit++) value = (value << 1) | (uint)((bytes[bit / 8] >> (7 - bit % 8)) & 1);
        return value;
    }

    private static byte[] Hello(uint protocol, int[] allowed)
    {
        var settings = Server.Medius.Program.Settings;
        int oldApp = settings.MagApplicationId; uint oldProtocol = settings.MagProtocolVersion;
        try
        {
            settings.MagApplicationId = 20231; settings.MagProtocolVersion = protocol;
            var maps = new MagMapsSession { AllowedFactions = allowed };
            var replies = maps.HandleMany(true, 20231, RawEnvelope(MagMessageCodec.SerializeForProtocol(new MagHello(), 20231, protocol)), DateTime.UtcNow);
            Check(replies.Count == 1, "MAPS hello must have one reply");
            return replies[0].Payload;
        }
        finally { settings.MagApplicationId = oldApp; settings.MagProtocolVersion = oldProtocol; }
    }

    public static void HelloMask()
    {
        // 2.12: NetMAPSHelloMessage 0x0038 is the 70-byte common header, the success and online bits,
        // then the u32 faction mask the client tests bit by bit for each faction it offers.
        foreach (var (allowed, mask) in new (int[], uint)[] { (null, 7), (new[] { 0, 2 }, 5), (new[] { 0 }, 1), (new[] { 0, 1, 2 }, 7) })
        {
            byte[] wire = Hello(1793, allowed);
            Check(wire[0] == 0x00 && wire[1] == 0x38, "2.12 hello must be 0x0038");
            Check(BitsAt(wire, 70 * 8, 2) == 3, "2.12 hello success and online bits");
            Check(BitsAt(wire, 70 * 8 + 2, 32) == mask, $"2.12 hello faction mask must be {mask}");
            Check(MagMessageCodec.TryParseForProtocol(wire, 20231, 1793, out var parsed) &&
                parsed is MagRetailMapsHelloResponse { FactionMask: var parsedMask } && parsedMask == mask, "2.12 hello must parse back");
        }
        // v1.0 (1740) carries the same field and takes the same derivation.
        byte[] v1Restricted = Hello(1740, new[] { 0, 2 });
        Check(v1Restricted[0] == 0x00 && v1Restricted[1] == 0x36 && BitsAt(v1Restricted, 70 * 8 + 2, 32) == 5, "v1.0 hello mask must follow the setting");
        // Unset: byte-identical to the fixed reply every client received before the setting reached the hello.
        foreach (uint protocol in new uint[] { 1740, 1793 })
        {
            byte[] before = MagMessageCodec.SerializeForProtocol(new MagRetailMapsHelloResponse
                { Success = true, Online = true, FactionMask = 7, AuxiliaryString = string.Empty, AuxiliaryValue = 0 }, 20231, protocol);
            Check(Hello(protocol, null).SequenceEqual(before), $"Unset factions changed the {protocol} hello bytes");
        }
    }

    public static void CreateRefusal()
    {
        var settings = Server.Medius.Program.Settings;
        int oldApp = settings.MagApplicationId; uint oldProtocol = settings.MagProtocolVersion;
        string directory = Path.Combine(Path.GetTempPath(), "mag-factions-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(directory);
        try
        {
            foreach (uint protocol in new uint[] { 1793, 1740 })
            {
                settings.MagApplicationId = 20231; settings.MagProtocolVersion = protocol;
                var store = new LocalCharacterStore(Path.Combine(directory, $"characters-{protocol}.json"), new SyntheticCommitter());
                var now = DateTime.UtcNow;
                MagMasSession SignedIn(int[] allowed)
                {
                    var mas = new MagMasSession { DevelopmentAuthEnabled = true, CharacterStorageEnabled = true, CharacterStore = store, AllowedFactions = allowed };
                    Send(mas, new MagHello(), protocol, now);
                    Send(mas, new MagProtocolInfo { ProtocolVersion = protocol }, protocol, now);
                    var auth = new MagRetailNpAuthenticateRequest { TransactionId = 1, FullTicketSize = 7, TicketChunkSize = 7, LastMessage = true };
                    Encoding.ASCII.GetBytes("faction").CopyTo(auth.TicketChunk, 0);
                    Check(Send(mas, auth, protocol, now).Count == 1 && mas.State == MagMasSession.SessionState.LocalDevelopmentAuthenticated,
                        $"{protocol} MAS sign-in");
                    return mas;
                }
                MagCreateCharacterResponse Create(MagMasSession mas, byte faction, int transaction)
                {
                    var replies = Send(mas, new MagCreateCharacterRequest { TransactionId = transaction, AccountName = "faction!" + faction,
                        Faction = faction, UniverseId = 26, NpId = new byte[36] }, protocol, now);
                    Check(replies.Count == 1, $"{protocol} create must always be answered");
                    if (protocol == 1793) Check(replies[0].Payload[0] == 0x02 && replies[0].Payload[1] == 0x4f, "2.12 create reply must be 0x024F");
                    Check(MagMessageCodec.TryParseForProtocol(replies[0].Payload, 20231, protocol, out var parsed) &&
                        parsed is MagCreateCharacterResponse response && response.TransactionId == transaction, $"{protocol} create reply");
                    return (MagCreateCharacterResponse)parsed;
                }

                var restricted = SignedIn(new[] { 0, 2 });
                var refused = Create(restricted, 1, 40);
                Check(refused.Result == MagNetResult.Error, $"{protocol} Raven create must be refused with Error (1), got {refused.Result}");
                Check(restricted.StorageStatus == "faction-unavailable" && restricted.CharacterCreateRefusal?.Contains("faction 1") == true,
                    $"{protocol} refusal must be logged: {restricted.StorageStatus}");
                Check(store.ReadForAccount("faction").Count == 0, $"{protocol} refused Raven character was stored");
                Check(restricted.State == MagMasSession.SessionState.LocalDevelopmentAuthenticated, $"{protocol} refusal must keep the signed-in phase");
                var valor = Create(restricted, 0, 41);
                Check(valor.Result == MagNetResult.Success && restricted.CharacterCreateRefusal == null, $"{protocol} Valor create must pass: {restricted.StorageStatus}");

                var unrestricted = SignedIn(null);
                Check(Create(unrestricted, 1, 42).Result == MagNetResult.Success, $"{protocol} unrestricted Raven create must pass: {unrestricted.StorageStatus}");
                Check(store.ReadForAccount("faction").Select(c => c.Faction).OrderBy(f => f).SequenceEqual(new byte[] { 0, 1 }), $"{protocol} stored factions");
            }
        }
        finally
        {
            settings.MagApplicationId = oldApp; settings.MagProtocolVersion = oldProtocol;
            Directory.Delete(directory, recursive: true);
        }
    }

    private static IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> Send(MagMasSession session, MagMessage message, uint protocol, DateTime now) =>
        session.HandleMany(true, 20231, RawEnvelope(MagMessageCodec.SerializeForProtocol(message, 20231, protocol)), now);

    private static RT_MSG_CLIENT_APP_TO_PLUGIN RawEnvelope(byte[] payload)
    {
        using var stream = new MemoryStream();
        using (var writer = new BinaryWriter(stream, Encoding.UTF8, leaveOpen: true))
        { writer.Write((ushort)payload.Length); writer.Write((byte)0); writer.Write(payload); }
        stream.Position = 0;
        using var reader = new MessageReader(stream);
        var envelope = new RT_MSG_CLIENT_APP_TO_PLUGIN(); envelope.Deserialize(reader);
        Check(envelope.IsValid, "Synthetic RT envelope rejected");
        return envelope;
    }
}
