using System.Text.Json.Nodes;
using Server.Medius;

internal static partial class LeadershipProgressionChecks
{
    // Keep the durable committer on Linux. On other hosts exercise the same
    // serialization, reopen and replay logic with the synthetic file writer.
    private static LocalCharacterStore AssistStore(string path, MagProgressionCatalog catalog)
    {
        var store = OperatingSystem.IsLinux() ? new LocalCharacterStore(path) : new LocalCharacterStore(path, new PlainFileCommitter());
        store.ProgressionCatalog = catalog;
        return store;
    }

    private const string AssistKind = "enemy_kill_assist";

    public static void AssistRewardAdmission() => WithDirectory(directory =>
    {
        const string capability = "assist_rewards_v1";
        const string flag = "assist_rewards_enabled";
        string path = Path.Combine(directory, "characters.json");
        var catalog = FragoActionCatalog("1", null);
        var missing = Load(directory, catalog);
        catalog["table"]!["Awards"]!["EnemyKillAssist"] = 2.5;
        var authored = Load(directory, catalog);
        var store = AssistStore(path, authored);
        Create(store, "alpha", "Alpha");
        WithAdmission(store, async (host, bridge, session) =>
        {
            Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "Older worker admission failed");
            Check(!bridge.Latest("reserve")["character"]!.AsObject().ContainsKey(flag),
                "Horizon sent an unknown assist field to the older worker");
        }, FragoCapability).GetAwaiter().GetResult();
        WithAdmission(store, async (host, bridge, session) =>
        {
            store.ProgressionCatalog = missing;
            Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "Missing award prevented joining");
            var disabled = bridge.Latest("reserve");
            Check(disabled["character"]![flag]!.GetValue<bool>() == false, "An absent award enabled assist XP");
            byte[] before = File.ReadAllBytes(path);
            store.ProgressionCatalog = authored;
            await SettleFragoReply(host, disabled, "unnegotiated-assist", qualifying: false, kind: AssistKind);
            Check(before.SequenceEqual(File.ReadAllBytes(path)), "Admission-disabled assist mutated the store");
            await Release(host, disabled).WaitAsync(AdmissionTimeout);

            Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "Authored assist prevented joining");
            var enabled = bridge.Latest("reserve");
            Check(enabled["character"]![flag]!.GetValue<bool>(), "The authored assist award did not enable XP");
            await SettleFragoReply(host, enabled, "qualified-assist", kind: AssistKind);
            var acknowledgement = bridge.Latest("progression_committed");
            Check(acknowledgement["match_experience"]!.GetValue<int>() == 4 &&
                acknowledgement["match_frago_points"]!.GetValue<int>() == 2,
                "Assist FRAGO depended on unrelated revive/support rules");
        }, FragoCapability, capability).GetAwaiter().GetResult();
    });

    public static void AssistRewardDurableSettlement() => WithDirectory(directory =>
    {
        const string match = "world-11-synthetic-assist-round";
        string path = Path.Combine(directory, "characters.json");
        JsonObject catalog = FragoActionCatalog("1", null);
        catalog["table"]!["Awards"]!["EnemyKillAssist"] = 2.5;
        var authored = Load(directory, catalog);
        var store = AssistStore(path, authored);
        Create(store, "alpha", "Alpha");

        Check(Parse(RewardReply(AssistKind, ",\"frago\":true"), out _), "Bridge rejected contextual assist");
        var badUnits = RewardReply(AssistKind, "");
        badUnits["rewards"]![0]!["units"] = 2;
        Check(!Parse(badUnits, out _), "Bridge admitted bulk assist");
        var seed = store.ApplyRewardForAccount("alpha", 1, "heal-fraction", match, "teammate_healed", 1);
        Check(seed.MatchFraction == 0.625f, "Assist carry fixture was not seeded");
        var earned = store.ApplyRewardForAccount("alpha", 1, "assist-first", match, AssistKind, 1, frago: true);
        Check(earned.MatchExperience == 6 && earned.MatchFraction == 0.125f && earned.MatchFragoPoints == 3,
            "Assist did not settle shared carry, base and contextual XP");
        var reopened = AssistStore(path, authored);
        byte[] saved = File.ReadAllBytes(path);
        var replay = reopened.ApplyRewardForAccount("alpha", 1, "assist-first", match, AssistKind, 1, frago: true);
        Check(replay.MatchExperience == earned.MatchExperience && saved.SequenceEqual(File.ReadAllBytes(path)),
            "Assist receipt was applied twice after reopen");
    });

    public static void VehicleAssistRewards() => WithDirectory(directory =>
    {
        var settings = Server.Medius.Program.Settings;
        uint previous = settings.MagProtocolVersion;
        try
        {
            foreach (var (protocol, catalogProtocol) in new[] { (1740u, 1793), (1793u, 1740), (1793u, 1793) })
            {
                settings.MagProtocolVersion = protocol;
                var catalog = FragoActionCatalog("1", null);
                var awards = catalog["table"]!["Awards"]!;
                awards["EnemyKillAssist"] = 3;
                awards["EnemyVehicleAssist"] = 5;
                awards["EnemyTurretAssist"] = 7;
                catalog["protocol_version"] = catalogProtocol;
                bool enabled = protocol == 1793 && catalogProtocol == 1793;
                var store = AssistStore(Path.Combine(directory, $"assists-{protocol}-{catalogProtocol}.json"), Load(directory, catalog));
                Create(store, "alpha", "Alpha");
                WithAdmission(store, async (host, bridge, session) =>
                {
                    Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "Assist admission failed");
                    var admitted = bridge.Latest("reserve");
                    var character = admitted["character"]!;
                    Check(character["vehicle_assist_rewards_enabled"]?.GetValue<bool>() == enabled,
                        "Vehicle assist XP did not follow the admitted protocol");
                    if (!enabled) return;
                    foreach (var (kind, total) in new[] { (AssistKind, 3), ("enemy_vehicle_assist", 8), ("enemy_turret_assist", 15) })
                    {
                        await SettleFragoReply(host, admitted, "synthetic-" + kind, qualifying: false, kind: kind);
                        Check(bridge.Latest("progression_committed")["match_experience"]!.GetValue<int>() == total,
                            $"Wrong assist settlement for {kind}");
                    }
                }, "assist_rewards_v1", "vehicle_assist_rewards_v1").GetAwaiter().GetResult();
            }
        }
        finally { settings.MagProtocolVersion = previous; }
    });
}
