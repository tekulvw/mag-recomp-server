using System.Reflection;
using System.Text;
using System.Text.Json.Nodes;
using RT.Models;
using RT.Models.MAG;
using Server.Common.Stream;
using Server.Medius;

// Invented depot rows, packs and records; no original catalog, account or captured bytes.
internal static class Economy212Checks
{
    private static void Check(bool value, string message) {if (!value) throw new Exception(message);}
    private static void Reject(Action action, string what)
    {try {action();} catch (InvalidDataException) {return;} throw new Exception("Invalid depot configuration accepted: " + what);}
    private static void Throws(Action action, string what)
    {try {action();} catch (ArgumentException) {return;} throw new Exception("Conflicting economy message accepted: " + what);}

    // Bits 9 and 12 are depot items (9 shared, 12 Raven only); bit 14 is a Valor-only pack item.
    private static void AddDepot(Character212Checks.Fixture fixture)
    {
        var items = fixture.Armory["items"].AsArray();
        foreach (var (wire, factions) in new[] {(9, new[] {0, 1, 2}), (12, new[] {1}), (14, new[] {0})})
            items.Add(new JsonObject {["wire_id"] = wire, ["available_bit"] = wire, ["authored_ref"] = "Synthetic/Depot" + wire,
                ["name"] = "synthetic-depot-" + wire, ["factions"] = new JsonArray(factions.Select(id => (JsonNode)id).ToArray()), ["primary_ammo"] = null});
        var factionRows = new JsonArray();
        for (int f = 0; f < 3; f++)
        {
            var rows = new JsonArray(new JsonObject {["order"] = 0, ["wire_id"] = 9, ["price"] = 500});
            if (f == 1) rows.Add(new JsonObject {["order"] = 1, ["wire_id"] = 12, ["price"] = 900});
            factionRows.Add(new JsonObject {["faction"] = f, ["items"] = rows});
        }
        fixture.Depot = Character212Checks.Identity(); fixture.Depot["schema_version"] = 1; fixture.Depot["factions"] = factionRows;
        fixture.Depot["unlock_products"] = new JsonObject {["ConsoleProducts"] = new JsonArray(new JsonObject {["index"] = 0, ["wire_ids"] = new JsonArray(14)}),
            ["AccountProducts"] = new JsonArray()};
        fixture.Write();
        fixture.Env["MAG_RETAIL_DEPOT_CATALOG"] = fixture.DepotPath;
    }

    private static bool Owns(MagCharacterGrants grants, int bit) => (grants.AvailableItems[bit >> 5] & (1u << (bit & 31))) != 0;

    public static void Codec()
    {
        foreach (short id in new short[] {short.MinValue, -1, 0, 159, short.MaxValue})
            foreach (ushort type in new[] {MagEconomy212Codec.PurchaseRequestType, MagEconomy212Codec.RefundRequestType})
            {
                byte[] wire = MagEconomy212Codec.SerializeItemRequest(type, id, 20231, 1793);
                Check(wire.SequenceEqual(new byte[] {(byte)(type >> 8), (byte)type, unchecked((byte)(id >> 8)), unchecked((byte)id)}), "Item request bytes changed");
                Check(MagEconomy212Codec.TryParseItemRequest(wire, 20231, 1793, out var parsedType, out var parsedId) && parsedType == type && parsedId == id, "Item request lost");
                Check(!MagEconomy212Codec.TryParseItemRequest(wire[..3], 20231, 1793, out _, out _) &&
                    !MagEconomy212Codec.TryParseItemRequest(wire.Concat(new byte[] {0}).ToArray(), 20231, 1793, out _, out _) &&
                    !MagEconomy212Codec.TryParseItemRequest(wire, 20231, 1740, out _, out _) && !MagEconomy212Codec.TryParseItemRequest(wire, 20230, 1793, out _, out _),
                    "Item request accepted with wrong length or profile");
            }
        byte[] assign = MagEconomy212Codec.SerializeAssignWalletRequest(-1, 7, 20231, 1793);
        Check(assign.SequenceEqual(new byte[] {0x02, 0x7b, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 7}) &&
            MagEconomy212Codec.TryParseAssignWalletRequest(assign, 20231, 1793, out int a, out int b) && a == -1 && b == 7, "Assign request bytes changed");
        Check(MagEconomy212Codec.RequestType(new byte[] {0x02, 0x79}, 20231, 1793) == null, "Wallet retrieval treated as an economy request");
        // Failure: type and one clear bit. Success: the bit then the full 1793 record.
        Check(MagEconomy212Codec.SerializeItemResponse(MagEconomy212Codec.PurchaseResponseType, false, null, 20231, 1793).SequenceEqual(new byte[] {0x02, 0x76, 0x00}),
            "Purchase failure bytes changed");
        var record = new MagCharacterRecord {Name = "Example", AccountId = 3, Level = 70, Patch212Unknown32 = new uint[] {0, 10_000_000, 0, 0, 0}};
        record.AvailableItems[0] = 0x81;
        byte[] success = MagEconomy212Codec.SerializeItemResponse(MagEconomy212Codec.RefundResponseType, true, record, 20231, 1793);
        byte[] notification = MagMessageCodec.SerializeForProtocol(new MagCharacterRecordNotification {Record = record}, 20231, 1793);
        Check(success.Length == notification.Length && (success[2] & 0x80) != 0, "Economy success is not one bit plus the 0x0267 record");
        Check(MagEconomy212Codec.TryParseItemResponse(success, 20231, 1793, out var replyType, out bool ok, out var parsed) && ok &&
            replyType == MagEconomy212Codec.RefundResponseType && parsed.Name == "Example" && parsed.AvailableItems[0] == 0x81 &&
            parsed.Patch212Unknown32[1] == 10_000_000, "Economy record lost");
        Check(!MagEconomy212Codec.TryParseItemResponse(success[..^1], 20231, 1793, out _, out _, out _), "Truncated economy record accepted");
        // 0x027C always carries both u32 values, even on failure.
        byte[] refused = MagEconomy212Codec.SerializeAssignWalletResponse(false, 0, 0, null, null, 20231, 1793);
        Check(refused.Length == 11 && refused.Take(2).SequenceEqual(new byte[] {0x02, 0x7c}) && refused.Skip(2).All(x => x == 0), "Assign failure layout changed");
        byte[] assigned = MagEconomy212Codec.SerializeAssignWalletResponse(true, 0, 0, new uint[23], record, 20231, 1793);
        Check(MagEconomy212Codec.TryParseAssignWalletResponse(assigned, 20231, 1793, out bool assignedOk, out _, out _, out var wallet, out var assignedRecord) &&
            assignedOk && wallet.Length == 23 && wallet.All(x => x == 0) && assignedRecord.Level == 70, "Assign success lost wallet or record");
        Throws(() => MagEconomy212Codec.SerializeItemResponse(MagEconomy212Codec.PurchaseResponseType, true, null, 20231, 1793), "success without record");
        Throws(() => MagEconomy212Codec.SerializeItemRequest(MagEconomy212Codec.PurchaseRequestType, 1, 20231, 1740), "1740 economy request");
        Throws(() => MagEconomy212Codec.SerializeAssignWalletResponse(true, 0, 0, new uint[22], record, 20231, 1793), "short wallet");
    }

    // Pack items are always granted with the depot catalog; the switch adds every depot item; it fails closed.
    public static void Profile()
    {
        using var fixture = new Character212Checks.Fixture();
        AddDepot(fixture);
        var off = fixture.Load();
        Check(!off.EverythingOwned && off.EverythingOwnedItemCount == 0 && Owns(off.Armory.GrantsForFaction(0), 14) &&
            !Owns(off.Armory.GrantsForFaction(1), 9) && !Owns(off.Armory.GrantsForFaction(1), 12), "Depot items granted without the switch");
        fixture.Env[MagRetail212CharacterProfile.EverythingOwnedVariable] = "1";
        var on = fixture.Load();
        Check(on.EverythingOwned && on.EverythingOwnedItemCount == 2, "Unexpected switch item count: " + on.EverythingOwnedItemCount);
        Check(Owns(on.Armory.GrantsForFaction(0), 9) && Owns(on.Armory.GrantsForFaction(0), 14) && !Owns(on.Armory.GrantsForFaction(0), 12), "Valor grants wrong");
        Check(Owns(on.Armory.GrantsForFaction(1), 12) && !Owns(on.Armory.GrantsForFaction(1), 14) && Owns(on.Armory.GrantsForFaction(2), 9), "Raven/SVER grants wrong");
        Check(on.Armory.GrantsForFaction(0).Skills[0] == 1u, "Starter skill grant lost");
        fixture.Env[MagRetail212CharacterProfile.EverythingOwnedVariable] = "yes"; Reject(() => fixture.Load(), "switch value");
        fixture.Env[MagRetail212CharacterProfile.EverythingOwnedVariable] = "1";
        fixture.Env.Remove("MAG_RETAIL_DEPOT_CATALOG"); Reject(() => fixture.Load(), "switch without depot");
        fixture.Env["MAG_RETAIL_DEPOT_CATALOG"] = fixture.DepotPath;
        File.AppendAllText(fixture.DepotPath, " "); Reject(() => fixture.Load(), "altered depot"); fixture.Write();
        fixture.Depot["factions"][0]["items"].AsArray().Add(new JsonObject {["wire_id"] = 4000}); fixture.Write();
        Reject(() => fixture.Load(), "depot item without an Armory row");
        fixture.Depot["factions"][0]["items"].AsArray().RemoveAt(1); fixture.Write();
        Check(fixture.Load().EverythingOwned, "Fixture not restored");
    }

    private static RT_MSG_CLIENT_APP_TO_PLUGIN Envelope(byte[] payload, byte pluginId)
    {
        using var stream = new MemoryStream();
        using (var writer = new BinaryWriter(stream, Encoding.UTF8, leaveOpen: true))
        { writer.Write((ushort)payload.Length); writer.Write(pluginId); writer.Write(payload); }
        stream.Position = 0;
        using var reader = new MessageReader(stream);
        var envelope = new RT_MSG_CLIENT_APP_TO_PLUGIN(); envelope.Deserialize(reader);
        return envelope;
    }

    // Every depot request after Ready is answered: success with the record (owning everything, showing the cash)
    // under the switch, an explicit failure without it; nothing is stored either way.
    public static void Session()
    {
        var settings = Server.Medius.Program.Settings;
        int oldApp = settings.MagApplicationId; uint oldProtocol = settings.MagProtocolVersion;
        using var fixture = new Character212Checks.Fixture();
        AddDepot(fixture);
        fixture.Env[MagRetail212CharacterProfile.EverythingOwnedVariable] = "1";
        try
        {
            settings.MagApplicationId = 20231; settings.MagProtocolVersion = 1793;
            var profile = fixture.Load();
            string path = Path.Combine(fixture.Directory, "characters.json");
            LocalCharacterStore Store(bool owned) => new LocalCharacterStore(path, new Character212Checks.SyntheticCommitter()) {
                LoadoutCatalog = profile.Armory, ProgressionCatalog = profile.Progression, SkillCatalog = profile.Skills, EverythingOwned212 = owned};
            var store = Store(true);
            Check(store.CreateForAccount(new MagCreateCharacterRequest {AccountName = "Example", Faction = 1, UniverseId = 26, NpId = new byte[36]}, "depot212").Result
                == MagNetResult.Success, "Synthetic character creation");
            byte[] stored = File.ReadAllBytes(path);
            var now = DateTime.UtcNow;
            var registry = new MagLoginRegistry();
            MagMlsSession Bind(LocalCharacterStore with, string key)
            {
                var ticket = registry.IssueForAccount("depot212", 1, 1, now);
                var session = new MagMlsSession {CharacterStore = with};
                Check(session.TryBind(new RT_MSG_CLIENT_CONNECT_TCP {AppId = 20231, TargetWorldId = 1, AccessToken = ticket.AccessToken, SessionKey = ticket.SessionKey},
                    registry, key, now) && session.Accept(now) && session.CompleteTransport(now), "Synthetic MLS bind failed");
                return session;
            }
            var mls = Bind(store, "synthetic-depot-212");
            byte[] purchase = MagEconomy212Codec.SerializeItemRequest(MagEconomy212Codec.PurchaseRequestType, 12, 20231, 1793);
            Check(mls.HandleMany(Envelope(purchase, 1), now).Count == 0 && mls.LastRefusal == "economy-before-ready", "Depot answered before Ready");
            mls.HandleMany(Envelope(MagMessageCodec.SerializeForProtocol(new MagHello(), 20231, 1793), 0), now);
            mls.HandleMany(Envelope(MagMessageCodec.SerializeForProtocol(new MagProtocolInfo {ProtocolVersion = 1793}, 20231, 1793), 1), now);
            foreach (var (request, reply) in new[] {
                (purchase, MagEconomy212Codec.PurchaseResponseType),
                (MagEconomy212Codec.SerializeItemRequest(MagEconomy212Codec.RefundRequestType, 12, 20231, 1793), MagEconomy212Codec.RefundResponseType)})
            {
                var answer = mls.HandleMany(Envelope(request, 1), now).Single();
                Check(MagEconomy212Codec.TryParseItemResponse(answer.Payload, 20231, 1793, out var type, out bool ok, out var record) && ok && type == reply &&
                    (record.AvailableItems[0] & (1u << 12)) != 0 && (record.AvailableItems[0] & (1u << 9)) != 0 && (record.AvailableItems[0] & (1u << 14)) == 0 &&
                    record.Patch212Unknown32[1] == LocalCharacterStore.EverythingOwnedCash212 && record.Patch212Unknown32[2] == 0,
                    $"Depot request {type:x4} not answered with the owning record: " + mls.StorageStatus);
            }
            var assigned = mls.HandleMany(Envelope(MagEconomy212Codec.SerializeAssignWalletRequest(2, 1, 20231, 1793), 1), now).Single();
            Check(MagEconomy212Codec.TryParseAssignWalletResponse(assigned.Payload, 20231, 1793, out bool assignedOk, out uint u1, out uint u2, out var wallet, out _) &&
                assignedOk && u1 == 0 && u2 == 0 && wallet.All(x => x == 0), "Assign wallet not answered with an empty wallet: " + mls.StorageStatus);
            var invalid = mls.HandleMany(Envelope(MagEconomy212Codec.SerializeItemRequest(MagEconomy212Codec.PurchaseRequestType, -1, 20231, 1793), 1), now).Single();
            Check(invalid.Payload.SequenceEqual(new byte[] {0x02, 0x76, 0x00}), "Purchase of item -1 succeeded");
            Check(mls.HandleMany(Envelope(new byte[] {0x02, 0x75, 0x00}, 1), now).Count == 0 && mls.LastRefusal == "malformed-economy-item-request", "Malformed purchase answered");
            Check(File.ReadAllBytes(path).SequenceEqual(stored), "A depot request changed the store");

            var plain = Bind(Store(false), "synthetic-depot-212-off");
            plain.HandleMany(Envelope(MagMessageCodec.SerializeForProtocol(new MagHello(), 20231, 1793), 0), now);
            plain.HandleMany(Envelope(MagMessageCodec.SerializeForProtocol(new MagProtocolInfo {ProtocolVersion = 1793}, 20231, 1793), 1), now);
            Check(plain.HandleMany(Envelope(purchase, 1), now).Single().Payload.SequenceEqual(new byte[] {0x02, 0x76, 0x00}), "Purchase succeeded without the switch");
            var plainRecord = Store(false).ReadForAccount("depot212").Single().ToRecord();
            Check((plainRecord.AvailableItems[0] & (1u << 12)) != 0 && plainRecord.Patch212Unknown32.All(x => x == 0),
                "The record's cash must come only from the store switch");
            registry.Release("synthetic-depot-212"); registry.Release("synthetic-depot-212-off");
        }
        finally { settings.MagApplicationId = oldApp; settings.MagProtocolVersion = oldProtocol; }
    }

    // Startup with the switch configures the store; v1.0 and bootstrap startups always leave it off.
    public static void StartupWiring()
    {
        using var fixture = new Character212Checks.Fixture();
        AddDepot(fixture);
        fixture.Env[MagRetail212CharacterProfile.EverythingOwnedVariable] = "1";
        var type = typeof(Server.Medius.Program);
        var names = new[] {"LoadoutCatalog", "ProgressionCatalog", "InitialSkillPoints", "StartingLevel", "SkillCatalog",
            "TrainingCompletionCatalog", "TrainingLevel", "RespecPointsFloor", "RespecFeeCap", "OpenMatchRowTtl", "EverythingOwned212"};
        var properties = names.Select(name => type.GetProperty(name, BindingFlags.Static | BindingFlags.Public)).ToArray();
        var previous = properties.Select(property => property.GetValue(null)).ToArray();
        var variables = fixture.Env.Keys.Concat(new[] {"MAG_WORLD_REGISTRY", "MAG_STARTING_LEVEL", "MAG_TRAINING_LEVEL", "MAG_RESPEC_POINTS_FLOOR", "MAG_RESPEC_FEE_CAP"})
            .Distinct().ToArray();
        var oldEnvironment = variables.ToDictionary(name => name, Environment.GetEnvironmentVariable);
        var settings = Server.Medius.Program.Settings;
        int oldApp = settings.MagApplicationId; uint oldProtocol = settings.MagProtocolVersion;
        var load = type.GetMethod("LoadCharacterCatalog", BindingFlags.Static | BindingFlags.NonPublic);
        try
        {
            settings.MagApplicationId = 20231; settings.MagProtocolVersion = 1793;
            foreach (string variable in variables) Environment.SetEnvironmentVariable(variable, fixture.Env.GetValueOrDefault(variable));
            load.Invoke(null, null);
            var store = Server.Medius.Program.CreateJsonCharacterStore(Path.Combine(fixture.Directory, "unopened.json"));
            Check(store.EverythingOwned212 && Owns(store.LoadoutCatalog.GrantsForFaction(1), 12), "Startup did not apply the everything-owned switch");
            Environment.SetEnvironmentVariable(MagRetail212CharacterProfile.EverythingOwnedVariable, null);
            load.Invoke(null, null);
            Check(!Server.Medius.Program.CreateJsonCharacterStore(Path.Combine(fixture.Directory, "unopened.json")).EverythingOwned212, "Switch stayed on after reload");
        }
        finally
        {
            settings.MagApplicationId = oldApp; settings.MagProtocolVersion = oldProtocol;
            foreach (var entry in oldEnvironment) Environment.SetEnvironmentVariable(entry.Key, entry.Value);
            for (int index = 0; index < properties.Length; index++) properties[index].SetValue(null, previous[index]);
        }
    }
}
