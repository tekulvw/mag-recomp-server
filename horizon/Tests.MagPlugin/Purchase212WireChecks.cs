using System.Text;
using RT.Models;
using RT.Models.MAG;
using Server.Common.Stream;
using Server.Medius;

// Invented ordinals and records; no original catalog, account or captured bytes.
internal static class Purchase212WireChecks
{
    private static void Check(bool value, string message) {if (!value) throw new Exception(message);}
    private static void Reject(Action action)
    {try {action();} catch (ArgumentException) {return;} throw new Exception("Conflicting purchase profile accepted");}

    public static void Run()
    {
        foreach (short id in new short[] {short.MinValue, -1, 0, 127, 128, 159, 160, short.MaxValue})
        {
            // Plain type + signed16; no common RSA/transaction header.
            byte[] expected = {0x02, 0x68, unchecked((byte)(id >> 8)), unchecked((byte)id)};
            var request = new MagPurchaseSkill212Request {SkillId = id};
            Check(MagMessageCodec.SerializeForProtocol(request, 20231, 1793).SequenceEqual(expected), "Signed16 purchase bytes changed");
            Check(MagMessageCodec.TryParseForProtocol(expected, 20231, 1793, out var parsed) &&
                parsed is MagPurchaseSkill212Request p && p.SkillId == id, "Signed16 purchase ordinal lost");
            Check(MagMessageCodec.TryParseClientForProtocol(expected, 20231, 1793, out var live) &&
                live is MagPurchaseSkill212Request {SkillId: var liveId} && liveId == id, "1793 purchase missing from live dispatch");
            for (int end = 0; end < expected.Length; end++)
                Check(!MagMessageCodec.TryParseForProtocol(expected[..end], 20231, 1793, out _), "Truncated purchase accepted");
            Check(!MagMessageCodec.TryParseForProtocol(expected.Concat(new byte[] {0}).ToArray(), 20231, 1793, out _), "Trailing purchase byte accepted");
            Reject(() => MagMessageCodec.SerializeForProtocol(request, 20231, 1740));
            Reject(() => MagMessageCodec.SerializeForApplication(request, 20231));
            Reject(() => MagMessageCodec.Serialize(request));
        }
        Reject(() => MagMessageCodec.SerializeForProtocol(new MagPurchaseSkillRequest {SkillId = 127}, 20231, 1793));
        var oldWire = MagMessageCodec.SerializeForProtocol(new MagPurchaseSkillRequest {SkillId = 127}, 20231, 1740);
        Check(oldWire.SequenceEqual(new byte[] {0x02, 0x50, 0x7f}), "Legacy purchase ordinal widened");
        Check(MagMessageCodec.TryParseClientForProtocol(oldWire, 20231, 1740, out var old) && old is MagPurchaseSkillRequest {SkillId: 127},
            "Legacy purchase dispatch changed");
        Check(!MagMessageCodec.TryParseForProtocol(new byte[] {0x02, 0x68, 0, 1}, 20230, 1793, out _), "Wrong app accepted purchase");
        Check(!MagMessageCodec.TryParseForProtocol(new byte[] {0x02, 0x68, 0, 1}, 20231, 1794, out _), "Unknown profile guessed purchase");

        var record = new MagCharacterRecord {Faction = 0, SkillSpecialty = 0, Level = 0, LeadershipLevel = 0, LastZonesMux = 0,
            Loadouts = Enumerable.Range(0, 5).Select(_ => new MagLoadout {UpdateId = 0}).ToArray(),
            Patch212Unknown16 = new ushort[] {0x1234,0,0x5678,0,0,0xabcd},
            Patch212Unknown32 = new uint[] {0x89abcdef,0,1,2,uint.MaxValue}};
        // The independently checked synthetic record has1967bits plus one zero pad.
        // Prefix its valid bits with the response success bit: now exactly246bytes.
        byte[] recordBytes = new byte[214].Concat(Convert.FromHexString(
            "24680000acf000000001579b13579bde000000000000000200000005fffffffe")).ToArray();
        foreach (bool success in new[] {false, true})
        {
            var expected = new byte[248]; expected[0] = 0x02; expected[1] = 0x69;
            for (int i = 0; i < recordBytes.Length; i++)
                expected[i + 2] = (byte)((recordBytes[i] >> 1) | (i == 0 ? 0 : recordBytes[i - 1] << 7));
            if (success) expected[2] |= 0x80;
            var wire = MagMessageCodec.SerializeForProtocol(new MagPurchaseSkillResponse {Success = success, Record = record}, 20231, 1793);
            Check(wire.SequenceEqual(expected), "Purchase response record is conditional or misaligned");
            Check(MagMessageCodec.TryParseForProtocol(wire, 20231, 1793, out var message) &&
                message is MagPurchaseSkillResponse p && p.Success == success &&
                p.Record.Patch212Unknown16.SequenceEqual(record.Patch212Unknown16) &&
                p.Record.Patch212Unknown32.SequenceEqual(record.Patch212Unknown32), "Purchase response lost its1793 record");
            Check(!MagMessageCodec.TryParseForProtocol(wire[..^1], 20231, 1793, out _), "Truncated response record accepted");
            Check(!MagMessageCodec.TryParseForProtocol(new byte[] {0x02, 0x69, success ? (byte)0x80 : (byte)0}, 20231, 1793, out _),
                "Purchase response accepted without its unconditional record");
            Check(!MagMessageCodec.TryParseClientForProtocol(wire, 20231, 1793, out _), "Server response entered client dispatch");
        }
    }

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

    // A live 1793 purchase is answered as 1740 answers it: through the same store, always with the full
    // record. The 1793 bootstrap profile loads no skill catalog, so every purchase is an explicit denial.
    public static void LiveDenial()
    {
        var settings = Server.Medius.Program.Settings;
        int oldApp = settings.MagApplicationId; uint oldProtocol = settings.MagProtocolVersion;
        string directory = Path.Combine(Path.GetTempPath(), "mag-purchase212-" + Guid.NewGuid().ToString("N"));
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
                registry, "synthetic-purchase-212", now) && mls.Accept(now) && mls.CompleteTransport(now), "Synthetic MLS bind failed");
            byte[] early = {0x02, 0x68, 0x00, 0x05};
            Check(mls.HandleMany(Envelope(early, 0), now).Count == 0, "Purchase answered before Ready");
            mls.HandleMany(Envelope(MagMessageCodec.SerializeForProtocol(new MagHello(), 20231, 1793), 0), now);
            mls.HandleMany(Envelope(MagMessageCodec.SerializeForProtocol(new MagProtocolInfo {ProtocolVersion = 1793}, 20231, 1793), 1), now);
            byte[] before = File.ReadAllBytes(Path.Combine(directory, "characters.json"));
            foreach (short id in new short[] {5, 0, 127, 128, 159, -1, short.MaxValue})
            {
                var reply = mls.HandleMany(Envelope(new byte[] {0x02, 0x68, unchecked((byte)(id >> 8)), unchecked((byte)id)}, 1), now).Single();
                Check(reply.PluginId == 1 && reply.Payload[0] == 0x02 && reply.Payload[1] == 0x69 &&
                    MagMessageCodec.TryParseForProtocol(reply.Payload, 20231, 1793, out var parsed) &&
                    parsed is MagPurchaseSkillResponse {Success: false} denial && denial.Record.Name == character.Name &&
                    denial.Record.AccountId == character.Id, $"1793 purchase {id} not answered with a recorded denial: " + mls.StorageStatus);
                Check(mls.StorageStatus == (id is >= 0 and <= 127 ? "skill-catalog-unavailable" : "invalid-skill-purchase"),
                    $"1793 purchase {id} denial reason: " + mls.StorageStatus);
            }
            Check(before.SequenceEqual(File.ReadAllBytes(Path.Combine(directory, "characters.json"))), "A denied purchase changed the store");
            // The 1740 signed-byte request is not a 1793 message.
            Check(mls.HandleMany(Envelope(new byte[] {0x02, 0x50, 0x05}, 1), now).Count == 0, "1793 accepted the 1740 purchase");
            registry.Release("synthetic-purchase-212");
        }
        finally
        {
            settings.MagApplicationId = oldApp; settings.MagProtocolVersion = oldProtocol;
            Directory.Delete(directory, true);
        }
    }
}
