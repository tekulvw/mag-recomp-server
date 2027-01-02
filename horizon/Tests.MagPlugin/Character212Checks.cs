using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json.Nodes;
using RT.Models;
using RT.Models.MAG;
using Server.Common.Stream;
using Server.Medius;

// Invented catalogs: a 160-skill tree, a four-level progression and a one-item Armory. The target identity
// metadata tests profile binding only; no original catalog, account or captured bytes are used.
internal static class Character212Checks
{
    private static void Check(bool value, string message) {if (!value) throw new Exception(message);}
    private static void Reject(Action action, string what)
    {try {action();} catch (InvalidDataException) {return;} throw new Exception("Invalid character profile accepted: " + what);}
    private const string Engine = "705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3";
    internal static JsonObject Identity() => new() {
        ["profile"] = "retail-v2.12-character", ["application_id"] = 20231, ["protocol_version"] = 1793,
        ["engine_sha256"] = Engine, ["source_sha256"] = new JsonObject {
            ["headers"] = "9845c9c024dddbe035578d0afe09fe3022b2d19a7969a89dd0701f8a8e391326",
            ["classes"] = "b6c722ac6acb53710b470b96e394942a03c223a08c0703c42b2d7024d6562325",
            ["equipment"] = "e187f6989d363aef7f782d7d23ef1e38fd94aa338c449b390836fb2137e9d53d"}};

    internal sealed class SyntheticCommitter : ICharacterStoreCommitter
    { public void WriteAtomically(string path, byte[] contents) => File.WriteAllBytes(path, contents); }

    internal sealed class Fixture : IDisposable
    {
        public readonly string Directory = Path.Combine(Path.GetTempPath(), "mag-character212-" + Guid.NewGuid().ToString("N"));
        public string ArmoryPath => Path.Combine(Directory, "retail-v212-lobby-armory.json");
        public string ProgressionPath => Path.Combine(Directory, "retail-v212-lobby-progression.json");
        public string SkillsPath => Path.Combine(Directory, "retail-v212-lobby-skills.json");
        public string ProfilePath => Path.Combine(Directory, "retail-v212-lobby-profile.json");
        public string DepotPath => Path.Combine(Directory, "retail-v212-lobby-depot.json");
        public JsonObject Armory, Progression, Skills, Manifest;
        /// <summary>An optional depot catalog; written and listed in the manifest only when set.</summary>
        public JsonObject Depot;
        public Dictionary<string, string> Env;

        public Fixture()
        {
            System.IO.Directory.CreateDirectory(Directory);
            JsonArray Kit(bool populated) { var items = new JsonArray(); for (int i = 0; i < 22; i++) items.Add(i == 0 && populated ? JsonValue.Create(0) : null); return items; }
            var factions = new JsonArray();
            for (int f = 0; f < 3; f++)
            {
                var kits = new JsonArray();
                for (int i = 0; i < 5; i++) kits.Add(new JsonObject {["update_id"] = 1, ["items"] = Kit(i < 3)});
                factions.Add(new JsonObject {["faction"] = f, ["loadouts"] = kits, ["available_item_bits"] = new JsonArray(0, 7), ["skill_ids"] = new JsonArray(0)});
            }
            Armory = Identity(); Armory["schema_version"] = 1;
            Armory["items"] = new JsonArray(new JsonObject {["wire_id"] = 0, ["available_bit"] = 0, ["authored_ref"] = "Synthetic/Primary",
                ["name"] = "synthetic-primary", ["factions"] = new JsonArray(0, 1, 2), ["primary_ammo"] = 7},
                new JsonObject {["wire_id"] = 7, ["available_bit"] = 7, ["authored_ref"] = "Synthetic/Gear",
                ["name"] = "synthetic-gear", ["factions"] = new JsonArray(0, 1, 2), ["primary_ammo"] = null});
            Armory["factions"] = factions;
            TrainingLevelChecks.Catalog(ProgressionPath, 4);
            Progression = JsonNode.Parse(File.ReadAllText(ProgressionPath)).AsObject();
            Progression["training_completion"] = new JsonObject {["completed_flag_mask"] = 1};
            foreach (var entry in Identity()) Progression[entry.Key] = entry.Value.DeepClone();
            // 160 skills. 0 is the free starter skill and awards bit 7; 1 is a root; 2 needs 1; 3 needs 1 and
            // prerequisite 2; 4 needs level 4; 5 is unavailable to faction 0; 159 needs 1; the rest are roots.
            var rows = new JsonArray();
            for (int i = 0; i < 160; i++)
            {
                var sides = new JsonArray();
                for (int f = 0; f < 3; f++) sides.Add(new JsonObject {["available"] = !(i == 5 && f == 0), ["equipment_bits"] = i == 0 ? new JsonArray(7) : new JsonArray()});
                rows.Add(new JsonObject {["ordinal"] = i, ["parent"] = i is 2 or 3 or 159 ? 1 : null, ["prerequisite"] = i == 3 ? 2 : null,
                    ["level_prerequisite"] = i == 4 ? 4 : 0, ["cost"] = i == 0 ? 0 : 1, ["category"] = 1, ["factions"] = sides});
            }
            Skills = Identity(); Skills["schema_version"] = 3; Skills["rules"] = "parent-tree";
            Skills["respec_fees"] = new JsonArray(1000, 3000, 5000); Skills["skills"] = rows;
            Manifest = Identity(); Manifest["format"] = "mag-retail-v212-lobby-v1";
            Manifest["policy"] = new JsonObject {["initial_level"] = 1, ["additional_skill_points"] = 0, ["additional_leadership_points"] = 0,
                ["authored_kits"] = 3, ["wire_loadouts"] = 5, ["update_id"] = 1, ["starter_skills"] = new JsonArray(0),
                ["training_flag_mask"] = 1, ["training_rewards"] = true, ["gameplay_worlds"] = false};
            Write();
            Env = new Dictionary<string, string> {
                ["MAG_CHARACTER_BOOTSTRAP_PROFILE"] = ProfilePath, ["MAG_RETAIL_ARMORY_CATALOG"] = ArmoryPath,
                ["MAG_PROGRESSION_CATALOG"] = ProgressionPath, ["MAG_RETAIL_SKILL_CATALOG"] = SkillsPath,
                ["MAG_TRAINING_COMPLETION_CATALOG"] = ProgressionPath, ["MAG_LOCAL_DME"] = "0"};
        }
        public void Write()
        {
            File.WriteAllText(ArmoryPath, Armory.ToJsonString()); File.WriteAllText(ProgressionPath, Progression.ToJsonString());
            File.WriteAllText(SkillsPath, Skills.ToJsonString());
            if (Depot != null) File.WriteAllText(DepotPath, Depot.ToJsonString());
            JsonObject Member(string path) => new() {["file"] = Path.GetFileName(path), ["sha256"] = Hash(path)};
            Manifest["catalogs"] = new JsonObject {["armory"] = Member(ArmoryPath), ["progression"] = Member(ProgressionPath), ["skills"] = Member(SkillsPath)};
            if (Depot != null) Manifest["catalogs"]["depot"] = Member(DepotPath);
            File.WriteAllText(ProfilePath, Manifest.ToJsonString());
        }
        internal static string Hash(string path) => Convert.ToHexString(SHA256.HashData(File.ReadAllBytes(path))).ToLowerInvariant();
        public MagRetail212CharacterProfile Load(int app = 20231, uint protocol = 1793) =>
            MagRetail212CharacterProfile.Load(app, protocol, name => Env.GetValueOrDefault(name));
        public void Dispose() => System.IO.Directory.Delete(Directory, true);
    }

    // The profile accepts and binds the skill and Training catalogs; every altered input fails closed.
    public static void Profile()
    {
        using var fixture = new Fixture();
        var profile = fixture.Load();
        Check(profile.Skills.ParentTreeRules && profile.Skills.MaximumSkillId == 159 && profile.Skills.RespecFees.SequenceEqual(new uint[] {1000, 3000, 5000}),
            "2.12 skill tree catalog not loaded");
        Check(profile.Training?.CompletedFlagMask == 1 && profile.Training.ExperienceBonus == 120, "Training rule not loaded");
        Check(profile.Armory.GrantsForFaction(2).Skills[0] == 1u && (profile.Armory.GrantsForFaction(2).AvailableItems[0] & 0x81u) == 0x81u, "Starter grants lost");
        Check(MagRetail212CharacterProfile.IsCharacterManifest(fixture.ProfilePath), "Character manifest not detected");
        Reject(() => MagRetail212BootstrapProfile.Load(20231, 1793, name => fixture.Env.GetValueOrDefault(name)), "character manifest as bootstrap");
        fixture.Env.Remove("MAG_TRAINING_COMPLETION_CATALOG");
        Check(fixture.Load().Training == null, "Training rule loaded without its setting");
        fixture.Env["MAG_TRAINING_COMPLETION_CATALOG"] = fixture.SkillsPath; Reject(() => fixture.Load(), "foreign Training path");
        fixture.Env["MAG_TRAINING_COMPLETION_CATALOG"] = fixture.ProgressionPath;
        Reject(() => fixture.Load(20230, 1793), "prototype app"); Reject(() => fixture.Load(20231, 1740), "1740 protocol");
        foreach (var (variable, value) in new[] {("MAG_LOCAL_DME", "1"), ("MAG_WORLD_REGISTRY", "/x/registry.json")})
        {
            fixture.Env[variable] = value; Reject(() => fixture.Load(), variable);
            if (variable == "MAG_LOCAL_DME") fixture.Env[variable] = "0"; else fixture.Env.Remove(variable);
        }
        // The opt-in single 2.12 world takes the local DME, and only together with it; never the registry.
        fixture.Env[MagRetail212CharacterProfile.LocalGameplayVariable] = "1";
        Reject(() => fixture.Load(), "local gameplay without MAG_LOCAL_DME=1");
        fixture.Env["MAG_LOCAL_DME"] = "1";
        Check(fixture.Load().Skills.MaximumSkillId == 159, "Opt-in local 2.12 world refused");
        fixture.Env["MAG_WORLD_REGISTRY"] = "/x/registry.json"; Reject(() => fixture.Load(), "registry with local gameplay");
        fixture.Env.Remove("MAG_WORLD_REGISTRY");
        fixture.Env[MagRetail212CharacterProfile.LocalGameplayVariable] = "yes"; Reject(() => fixture.Load(), "malformed opt-in");
        fixture.Env[MagRetail212CharacterProfile.LocalGameplayVariable] = "0"; Reject(() => fixture.Load(), "local DME with the opt-in off");
        fixture.Env.Remove(MagRetail212CharacterProfile.LocalGameplayVariable); fixture.Env["MAG_LOCAL_DME"] = "0";
        foreach (string variable in new[] {"MAG_RETAIL_SKILL_CATALOG", "MAG_RETAIL_ARMORY_CATALOG", "MAG_PROGRESSION_CATALOG"})
        {
            string previous = fixture.Env[variable]; fixture.Env.Remove(variable); Reject(() => fixture.Load(), "missing " + variable);
            fixture.Env[variable] = previous;
        }
        File.AppendAllText(fixture.SkillsPath, " "); Reject(() => fixture.Load(), "altered skills"); fixture.Write();
        void Mutated(string what, Action change, Action restore) { change(); fixture.Write(); Reject(() => fixture.Load(), what); restore(); fixture.Write(); }
        Mutated("bootstrap profile name", () => fixture.Skills["profile"] = "retail-v2.12-bootstrap", () => fixture.Skills["profile"] = "retail-v2.12-character");
        Mutated("v1 skill schema", () => fixture.Skills["schema_version"] = 2, () => fixture.Skills["schema_version"] = 3);
        Mutated("161 skills", () => fixture.Skills["skills"].AsArray().Add(fixture.Skills["skills"][159].DeepClone()),
            () => fixture.Skills["skills"].AsArray().RemoveAt(160));
        Mutated("ordinal gap", () => fixture.Skills["skills"][7]["ordinal"] = 8, () => fixture.Skills["skills"][7]["ordinal"] = 7);
        Mutated("unresolved parent", () => fixture.Skills["skills"][2]["parent"] = 2, () => fixture.Skills["skills"][2]["parent"] = 1);
        Mutated("parent cycle", () => fixture.Skills["skills"][1]["parent"] = 2, () => fixture.Skills["skills"][1]["parent"] = null);
        Mutated("costly starter", () => fixture.Skills["skills"][0]["cost"] = 1, () => fixture.Skills["skills"][0]["cost"] = 0);
        Mutated("no starter grant", () => fixture.Armory["factions"][1]["skill_ids"] = new JsonArray(),
            () => fixture.Armory["factions"][1]["skill_ids"] = new JsonArray(0));
        Mutated("starter equipment not owned", () => fixture.Armory["factions"][0]["available_item_bits"] = new JsonArray(0),
            () => fixture.Armory["factions"][0]["available_item_bits"] = new JsonArray(0, 7));
        Mutated("training mask", () => fixture.Progression["training_completion"]["completed_flag_mask"] = 4,
            () => fixture.Progression["training_completion"]["completed_flag_mask"] = 1);
        Mutated("gameplay policy", () => fixture.Manifest["policy"]["gameplay_worlds"] = true, () => fixture.Manifest["policy"]["gameplay_worlds"] = false);
        Check(fixture.Load().Skills.ParentTreeRules, "Fixture not restored");
    }

    // Purchases follow the tree; ordinals up to 159 are accepted; respec refunds tree skills and keeps the starter.
    public static void TreePurchasesAndRespec()
    {
        using var fixture = new Fixture();
        var profile = fixture.Load();
        var store = new LocalCharacterStore(Path.Combine(fixture.Directory, "characters.json"), new SyntheticCommitter()) {
            LoadoutCatalog = profile.Armory, ProgressionCatalog = profile.Progression, SkillCatalog = profile.Skills,
            TrainingCompletionCatalog = profile.Training, StartingLevel = 3, RespecPointsFloor = 3000, RespecFeeCap = 3000};
        Check(store.CreateForAccount(new MagCreateCharacterRequest {AccountName = "Example", Faction = 0, UniverseId = 26, NpId = new byte[36]}, "tree212").Result
            == MagNetResult.Success, "Synthetic character creation");
        var created = store.ReadForAccount("tree212").Single().ToRecord();
        Check(created.Level == 3 && created.SkillPoints == 4 && created.Skills[0] == 1u && (created.AvailableItems[0] & 0x80u) != 0,
            $"Creation grants: level {created.Level} points {created.SkillPoints} skills {created.Skills[0]:x}");
        string Buy(int id) => store.PurchaseSkillForAccount("tree212", 1, id).Reason;
        foreach (var (id, reason) in new (int, string)[] {
            (4, "skill-level-prerequisite-not-met"), (5, "skill-unavailable-for-faction"), (2, "skill-parent-not-owned"),
            (0, "skill-already-owned"), (1, "skill-purchase-committed"), (1, "skill-already-owned"), (3, "skill-prerequisite-not-owned"),
            (2, "skill-purchase-committed"), (3, "skill-purchase-committed"), (159, "skill-purchase-committed"),
            (6, "insufficient-skill-points"), (160, "invalid-skill-purchase"), (-1, "invalid-skill-purchase"), (short.MaxValue, "invalid-skill-purchase")})
            Check(Buy(id) == reason, $"Purchase {id}: expected {reason}, got {Buy(id)}");
        var bought = store.ReadForAccount("tree212").Single().ToRecord();
        Check(bought.SkillPoints == 0 && bought.Skills[0] == 0xFu && bought.Skills[4] == 0x80000000u, "Tree purchases not recorded in five words");
        var respec = store.RespecSkillsForAccount("tree212", 1);
        Check(respec.Result == MagNetResult.Success && respec.Fee == 1000 && respec.RefundedSkillPoints == 4, "Respec: " + respec.Reason);
        Check(respec.Record.SkillPoints == 4 && respec.Record.Skills[0] == 1u && respec.Record.Skills.Skip(1).All(word => word == 0) &&
            (respec.Record.AvailableItems[0] & 0x80u) != 0 && respec.Record.RespecPoints >= 3000, "Respec kept tree skills or lost the starter grant");
        // A second respec costs the authored 3000, which the 3000 cap and floor keep affordable.
        Check(store.RespecSkillsForAccount("tree212", 1) is {Result: MagNetResult.Success, Fee: 3000}, "Capped second respec");
        Check(store.RespecSkillsForAccount("tree212", 1) is {Result: MagNetResult.Success, Fee: 3000}, "Capped third respec (authored 5000)");
    }

    // Every UnlockTable product's items are owned by every character of their factions: merged on read,
    // never stored, whatever the client reports. Without a depot catalog nothing changes.
    public static void EntitledItems()
    {
        using var fixture = new Fixture();
        var items = fixture.Armory["items"].AsArray();
        items.Add(new JsonObject {["wire_id"] = 300, ["available_bit"] = 300, ["authored_ref"] = "Synthetic/ProductRifle",
            ["name"] = "synthetic-product-rifle", ["factions"] = new JsonArray(0, 1), ["primary_ammo"] = 30});
        items.Add(new JsonObject {["wire_id"] = 1325, ["available_bit"] = 301, ["authored_ref"] = "Synthetic/ProductGear",
            ["name"] = "synthetic-product-gear", ["factions"] = new JsonArray(2), ["primary_ammo"] = null});
        fixture.Write();
        string depotPath = Path.Combine(fixture.Directory, "retail-v212-lobby-depot.json");
        var depot = Identity(); depot["schema_version"] = 1;
        depot["unlock_products"] = new JsonObject {
            ["ConsoleProducts"] = new JsonArray(
                new JsonObject {["index"] = 0, ["identifier"] = "synthetic-pack", ["wire_ids"] = new JsonArray(300), ["entitlement_gated"] = true},
                new JsonObject {["index"] = 1, ["identifier"] = "synthetic-title", ["wire_ids"] = new JsonArray(1325, 300), ["title_gated"] = true}),
            ["AccountProducts"] = new JsonArray()};
        File.WriteAllText(depotPath, depot.ToJsonString());
        bool Has(MagCharacterGrants grants, int bit) => (grants.AvailableItems[bit >> 5] & (1u << (bit & 31))) != 0;

        var plain = fixture.Load();
        Check(plain.EntitlementCatalogSha256 == null && plain.Armory.EntitledItemCount == 0 && !Has(plain.Armory.GrantsForFaction(0), 300),
            "Product items granted without a depot catalog");
        MagLoadout Kit(short primary) { var kit = new MagLoadout {UpdateId = 1, Items = Enumerable.Repeat((short)-1, 22).ToArray()}; kit.Items[0] = primary; return kit; }
        string Save(MagRetail212CharacterProfile profile, string account)
        {
            var store = new LocalCharacterStore(Path.Combine(fixture.Directory, account + ".json"), new SyntheticCommitter()) {
                LoadoutCatalog = profile.Armory, ProgressionCatalog = profile.Progression, SkillCatalog = profile.Skills};
            Check(store.CreateForAccount(new MagCreateCharacterRequest {AccountName = "Example", Faction = 0, UniverseId = 26, NpId = new byte[36]}, account).Result
                == MagNetResult.Success, "Synthetic character creation");
            return store.SaveLoadoutForAccount(account, 1, 1, Kit(300)).Reason;
        }
        Check(Save(plain, "plain212").StartsWith("loadout-item-not-owned"), "A product rifle was saved without its grant");

        fixture.Env[MagRetail212CharacterProfile.DepotVariable] = depotPath;
        var granted = fixture.Load();
        Check(granted.EntitlementCatalogSha256?.Length == 64 && granted.Armory.EntitledItemCount == 2, "Depot products not granted");
        Check(Has(granted.Armory.GrantsForFaction(0), 300) && Has(granted.Armory.GrantsForFaction(1), 300) && !Has(granted.Armory.GrantsForFaction(2), 300) &&
            Has(granted.Armory.GrantsForFaction(2), 301) && !Has(granted.Armory.GrantsForFaction(0), 301) &&
            Has(granted.Armory.GrantsForFaction(0), 0) && Has(granted.Armory.GrantsForFaction(0), 7) && granted.Armory.GrantsOrdinal(1, 300),
            "Product items not granted to exactly their factions, or starter grants lost");
        string saved = Save(granted, "granted212");
        Check(saved == "loadout-committed", "A granted product rifle was refused: " + saved);
        var record = new LocalCharacterStore(Path.Combine(fixture.Directory, "granted212.json"), new SyntheticCommitter()) {
            LoadoutCatalog = granted.Armory, ProgressionCatalog = granted.Progression, SkillCatalog = granted.Skills}.ReadForAccount("granted212").Single();
        Check(record.UnlockedItems == null || record.UnlockedItems.All(word => word == 0), "Product grant persisted as an unlock");
        Check((record.ToRecord().AvailableItems[300 >> 5] & (1u << (300 & 31))) != 0, "Product grant missing from the record");

        // The depot must be the same 2.12 identity, a sibling of the manifest, and name only Armory items.
        depot["profile"] = "retail-v2.12-bootstrap"; File.WriteAllText(depotPath, depot.ToJsonString()); Reject(() => fixture.Load(), "foreign depot identity");
        depot["profile"] = "retail-v2.12-character"; depot["unlock_products"]["AccountProducts"] = new JsonArray(new JsonObject {["index"] = 0, ["wire_ids"] = new JsonArray(999)});
        File.WriteAllText(depotPath, depot.ToJsonString()); Reject(() => fixture.Load(), "unknown product item");
        depot["unlock_products"]["AccountProducts"] = new JsonArray(new JsonObject {["index"] = 3, ["wire_ids"] = new JsonArray()});
        File.WriteAllText(depotPath, depot.ToJsonString()); Reject(() => fixture.Load(), "products out of index order");
        fixture.Env[MagRetail212CharacterProfile.DepotVariable] = Path.Combine(Path.GetTempPath(), "retail-v212-lobby-depot.json"); Reject(() => fixture.Load(), "depot outside the bundle");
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

    // With the profile's Training rule, a 1793 completion is rewarded once and answered with the 0x0267 record.
    public static void TrainingAndPurchaseOverMls()
    {
        var settings = Server.Medius.Program.Settings;
        int oldApp = settings.MagApplicationId; uint oldProtocol = settings.MagProtocolVersion;
        using var fixture = new Fixture();
        try
        {
            settings.MagApplicationId = 20231; settings.MagProtocolVersion = 1793;
            var profile = fixture.Load();
            var store = new LocalCharacterStore(Path.Combine(fixture.Directory, "characters.json"), new SyntheticCommitter()) {
                LoadoutCatalog = profile.Armory, ProgressionCatalog = profile.Progression, SkillCatalog = profile.Skills,
                TrainingCompletionCatalog = profile.Training, TrainingLevel = 4};
            Check(store.CreateForAccount(new MagCreateCharacterRequest {AccountName = "Example", Faction = 1, UniverseId = 26, NpId = new byte[36]}, "mls212").Result
                == MagNetResult.Success, "Synthetic character creation");
            var now = DateTime.UtcNow;
            var registry = new MagLoginRegistry();
            var ticket = registry.IssueForAccount("mls212", 1, 1, now);
            var mls = new MagMlsSession {CharacterStore = store};
            Check(mls.TryBind(new RT_MSG_CLIENT_CONNECT_TCP {AppId = 20231, TargetWorldId = 1, AccessToken = ticket.AccessToken, SessionKey = ticket.SessionKey},
                registry, "synthetic-character-212", now) && mls.Accept(now) && mls.CompleteTransport(now), "Synthetic MLS bind failed");
            mls.HandleMany(Envelope(MagMessageCodec.SerializeForProtocol(new MagHello(), 20231, 1793), 0), now);
            mls.HandleMany(Envelope(MagMessageCodec.SerializeForProtocol(new MagProtocolInfo {ProtocolVersion = 1793}, 20231, 1793), 1), now);
            var training = MagMessageCodec.SerializeForProtocol(new MagTrainingCompletedRequest(), 20231, 1793);
            for (int attempt = 0; attempt < 2; attempt++)
            {
                var reply = mls.HandleMany(Envelope(training, 1), now).Single();
                Check(reply.Payload[0] == 0x02 && reply.Payload[1] == 0x67 && MagMessageCodec.TryParseForProtocol(reply.Payload, 20231, 1793, out var parsed) &&
                    parsed is MagCharacterRecordNotification {Record: var record} && record.Level == 4 && (record.Flags & 1) != 0,
                    $"Training attempt {attempt} not rewarded: " + mls.StorageStatus);
                Check(mls.StorageStatus == (attempt == 0 ? "training-completed" : "training-already-completed"), "Training status: " + mls.StorageStatus);
            }
            foreach (var (id, success) in new (short, bool)[] {(159, false), (1, true), (159, true), (160, false)})
            {
                var reply = mls.HandleMany(Envelope(new byte[] {0x02, 0x68, unchecked((byte)(id >> 8)), unchecked((byte)id)}, 1), now).Single();
                Check(MagMessageCodec.TryParseForProtocol(reply.Payload, 20231, 1793, out var parsed) && parsed is MagPurchaseSkillResponse response &&
                    response.Success == success && ((response.Record.Skills[4] & 0x80000000u) != 0) == (id == 159 && success || id == 160),
                    $"1793 purchase {id}: " + mls.StorageStatus);
            }
            registry.Release("synthetic-character-212");
        }
        finally { settings.MagApplicationId = oldApp; settings.MagProtocolVersion = oldProtocol; }
    }

    // Startup under 1793 with a character manifest configures skills, Training and the operator settings.
    public static void StartupWiring()
    {
        using var fixture = new Fixture();
        var type = typeof(Server.Medius.Program);
        var names = new[] {"LoadoutCatalog", "ProgressionCatalog", "InitialSkillPoints", "StartingLevel", "SkillCatalog",
            "TrainingCompletionCatalog", "TrainingLevel", "RespecPointsFloor", "RespecFeeCap", "OpenMatchRowTtl"};
        var properties = names.Select(name => type.GetProperty(name, BindingFlags.Static | BindingFlags.Public)).ToArray();
        var previous = properties.Select(property => property.GetValue(null)).ToArray();
        fixture.Env["MAG_TRAINING_LEVEL"] = "4"; fixture.Env["MAG_RESPEC_POINTS_FLOOR"] = "3000"; fixture.Env["MAG_RESPEC_FEE_CAP"] = "3000";
        var variables = fixture.Env.Keys.Concat(new[] {"MAG_WORLD_REGISTRY", "MAG_STARTING_LEVEL", "MAG_CAREER_STATISTICS_212"}).Distinct().ToArray();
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
            Check(store.SkillCatalog?.ParentTreeRules == true && store.TrainingCompletionCatalog?.CompletedFlagMask == 1 && store.TrainingLevel == 4 &&
                store.RespecPointsFloor == 3000 && store.RespecFeeCap == 3000 && store.StartingLevel == null && store.LoadoutCatalog != null,
                "Program did not configure the 2.12 character store");
            Check(!store.CareerStatisticsEnabled, "Statistics must default off");
            Environment.SetEnvironmentVariable("MAG_CAREER_STATISTICS_212", "1");
            load.Invoke(null, null);
            Check(Server.Medius.Program.CreateJsonCharacterStore(Path.Combine(fixture.Directory, "unopened.json")).CareerStatisticsEnabled, "Statistics missing on 1793");
            settings.MagProtocolVersion = 1740;
            try {load.Invoke(null, null); throw new Exception("Statistics enabled for 1740");}
            catch (TargetInvocationException error) when (error.InnerException is InvalidDataException) { }
            settings.MagProtocolVersion = 1793;
            Environment.SetEnvironmentVariable("MAG_CAREER_STATISTICS_212", "true");
            try {load.Invoke(null, null); throw new Exception("Non-numeric statistics flag accepted");}
            catch (TargetInvocationException error) when (error.InnerException is InvalidDataException) { }
            Environment.SetEnvironmentVariable("MAG_CAREER_STATISTICS_212", "0");
            load.Invoke(null, null);
            Check(!Server.Medius.Program.CreateJsonCharacterStore(Path.Combine(fixture.Directory, "unopened.json")).CareerStatisticsEnabled, "Statistics stayed on");
            Environment.SetEnvironmentVariable("MAG_TRAINING_LEVEL", "5");
            try {load.Invoke(null, null); throw new Exception("Training level above the catalog's maximum accepted");}
            catch (TargetInvocationException error) when (error.InnerException is InvalidDataException) { }
            Check(!File.Exists(Path.Combine(fixture.Directory, "unopened.json")), "Catalog startup unexpectedly opened a character store");
        }
        finally
        {
            settings.MagApplicationId = oldApp; settings.MagProtocolVersion = oldProtocol;
            foreach (var entry in oldEnvironment) Environment.SetEnvironmentVariable(entry.Key, entry.Value);
            for (int index = 0; index < properties.Length; index++) properties[index].SetValue(null, previous[index]);
        }
    }
}
