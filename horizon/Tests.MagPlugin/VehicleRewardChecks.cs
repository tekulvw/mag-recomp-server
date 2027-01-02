using System.Text.Json.Nodes;
using Server.Medius;

internal static partial class LeadershipProgressionChecks
{
    private const string VehicleKind = "enemy_vehicle_destroyed";
    private const string VehicleCapability = "vehicle_destroyed_rewards_v1";
    private const string VehicleFlag = "vehicle_destroyed_rewards_enabled";

    private static JsonObject VehicleCatalog(string price, int application = 20231)
    {
        var catalog = FragoCatalog("1");
        catalog["application_id"] = application;
        if (price != null) catalog["table"]!["Awards"]!["EnemyVehicleDestroyed"] = JsonNode.Parse(price);
        return catalog;
    }

    public static void VehicleRewardAdmission() => WithDirectory(directory =>
    {
        foreach (var (app, protocol, price, capabilities, enabled) in new (int, uint, string, string[], bool?)[] {
            (20231, 1740, "7", new[] { FragoCapability }, null),
            (20230, 1740, "7", new[] { VehicleCapability }, false),
            (20231, 1725, "7", new[] { VehicleCapability }, false),
            (20231, 1740, null, new[] { VehicleCapability }, false),
            (20231, 1740, "7", new[] { VehicleCapability }, true),
            (20231, 1740, "7", new[] { VehicleCapability, FragoCapability }, true)
        })
        {
            string path = Path.Combine(directory, $"{Guid.NewGuid():N}.json");
            var store = new LocalCharacterStore(path) { ProgressionCatalog = Load(directory, VehicleCatalog(price, app), app) };
            Create(store, "alpha", "Alpha");
            var settings = Server.Medius.Program.Settings;
            uint previousProtocol = settings.MagProtocolVersion;
            settings.MagProtocolVersion = protocol;
            try
            {
                WithAdmission(store, async (host, bridge, session) =>
                {
                    Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "Vehicle XP admission failed");
                    var reserve = bridge.Latest("reserve");
                    var character = reserve["character"]!.AsObject();
                    Check(character.ContainsKey(VehicleFlag) == enabled.HasValue && character[VehicleFlag]?.GetValue<bool>() == enabled,
                        "Wrong vehicle XP admission gate");
                    if (app != 20231) return;
                    store.ProgressionCatalog = Load(directory, VehicleCatalog("7"));
                    byte[] before = File.ReadAllBytes(path);
                    bool bonus = capabilities.Contains(FragoCapability);
                    if (enabled != true || !bonus)
                    {
                        await SettleFragoReply(host, reserve, "vehicle-refusal", qualifying: enabled == true, kind: VehicleKind);
                        Check(before.SequenceEqual(File.ReadAllBytes(path)), "Unnegotiated vehicle award was committed");
                    }
                    if (enabled == true && bonus)
                    {
                        await SettleFragoReply(host, reserve, "vehicle-qualified", kind: VehicleKind);
                        var ack = bridge.Latest("progression_committed");
                        Check(ack["match_experience"]!.GetValue<int>() == 14 && ack["match_frago_points"]!.GetValue<int>() == 7,
                            "Missing vehicle XP or FRAGO points");
                    }
                }, app, capabilities).GetAwaiter().GetResult();
            }
            finally { settings.MagProtocolVersion = previousProtocol; }
        }
    });

    public static void VehicleRewardSettlement() => WithDirectory(directory =>
    {
        foreach (string invalid in new[] { "-0.5", "1e100", "null", "true", "\"7\"" })
        {
            try { Load(directory, VehicleCatalog(invalid)); }
            catch (InvalidDataException) { continue; }
            throw new Exception("Invalid vehicle price accepted");
        }
        foreach (string context in new[] { "", ",\"frago\":true" })
        foreach (int units in new[] { 0, 1, 2 })
        {
            var reply = RewardReply(VehicleKind, context);
            reply["rewards"]![0]!["units"] = units;
            Check(Parse(reply, out _) == (units == 1), "Wrong vehicle receipt units");
        }
        const string match = "world-11-vehicle";
        string path = Path.Combine(directory, "characters.json");
        var store = new LocalCharacterStore(path) { ProgressionCatalog = Load(directory, VehicleCatalog("7.5")) };
        Create(store, "alpha", "Alpha");
        var first = store.ApplyRewardForAccount("alpha", 1, "first", match, VehicleKind, 1);
        Check(first.MatchExperience == 7 && first.MatchFraction == 0.5f, "Ordinary vehicle price or carry lost");
        var second = store.ApplyRewardForAccount("alpha", 1, "next", match, VehicleKind, 1, frago: true);
        Check(second.MatchExperience == 23 && second.MatchFragoPoints == 8, "Vehicle bonus before carry");
        var reopened = new LocalCharacterStore(path) { ProgressionCatalog = Load(directory, VehicleCatalog(null)) };
        byte[] saved = File.ReadAllBytes(path);
        var replay = reopened.ApplyRewardForAccount("alpha", 1, "next", match, VehicleKind, 1, frago: true);
        Check(replay.MatchExperience == 23 && saved.SequenceEqual(File.ReadAllBytes(path)), "Repeated vehicle award after reopen");
    });
}
