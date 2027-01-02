using Server.Medius;

internal static partial class LeadershipProgressionChecks
{
    public static void VehicleDestroyedReward() => WithDirectory(directory =>
    {
        const string kind = "enemy_vehicle_destroyed";
        const string capability = "vehicle_destroyed_rewards_v1";
        const string flag = "vehicle_destroyed_rewards_enabled";
        var settings = Server.Medius.Program.Settings;
        uint previous = settings.MagProtocolVersion;
        try
        {
            var catalog = FragoActionCatalog("1", null);
            catalog["protocol_version"] = 1793;
            var missing = Load(directory, catalog);
            catalog["table"]!["Awards"]!["EnemyVehicleDestroyed"] = -1;
            bool refused = false;
            try { Load(directory, catalog); }
            catch (InvalidDataException) { refused = true; }
            Check(refused, "Negative destruction award accepted");
            catalog["table"]!["Awards"]!["EnemyVehicleDestroyed"] = 7;
            var authored = Load(directory, catalog);
            catalog["protocol_version"] = 1740;
            var old = Load(directory, catalog);
            Check(Parse(RewardReply(kind, ",\"frago\":true"), out _), "Bridge rejected contextual vehicle reward");
            var bulk = RewardReply(kind, "");
            bulk["rewards"]![0]!["units"] = 2;
            Check(!Parse(bulk, out _), "Bulk vehicle reward accepted");
            foreach (var (protocol, rules, enabled) in new[] {
                (1740u, authored, false), (1793u, old, false), (1793u, missing, false), (1793u, authored, true) })
            {
                settings.MagProtocolVersion = protocol;
                string path = Path.Combine(directory, Guid.NewGuid() + ".json");
                ICharacterStoreCommitter writer = OperatingSystem.IsLinux() ? new AtomicCharacterStoreCommitter() : new PlainFileCommitter();
                var store = new LocalCharacterStore(path, writer) { ProgressionCatalog = rules };
                Create(store, "alpha", "Alpha");
                WithAdmission(store, async (host, bridge, session) =>
                {
                    Check((await BeginJoin(host, session).WaitAsync(AdmissionTimeout)).Result == 0, "Vehicle admission failed");
                    var admission = bridge.Latest("reserve");
                    Check(admission["character"]![flag]!.GetValue<bool>() == enabled, "Wrong vehicle XP admission");
                    byte[] before = File.ReadAllBytes(path);
                    store.ProgressionCatalog = authored;
                    await SettleFragoReply(host, admission, "vehicle-first", kind: kind);
                    if (!enabled)
                    {
                        Check(before.SequenceEqual(File.ReadAllBytes(path)), "Disabled vehicle award changed store");
                        return;
                    }
                    var ack = bridge.Latest("progression_committed");
                    Check(ack["match_experience"]!.GetValue<int>() == 14 && ack["match_frago_points"]!.GetValue<int>() == 7,
                        "Authored vehicle XP and FRAGO not committed");
                    var reopened = new LocalCharacterStore(path, writer) { ProgressionCatalog = authored };
                    var saved = File.ReadAllBytes(path);
                    string match = $"world-{host.World.WorldId}-synthetic-match-123";
                    var replay = reopened.ApplyRewardForAccount("alpha", 1, "vehicle-first", match, kind, 1, frago: true);
                    Check(replay.Duplicate && replay.MatchExperience == 14 && saved.SequenceEqual(File.ReadAllBytes(path)), "Vehicle replay changed XP");
                    var hull = reopened.ApplyRewardForAccount("alpha", 1, "vehicle-next", match, kind, 1);
                    var occupant = reopened.ApplyRewardForAccount("alpha", 1, "driver", match, "enemy_killed", 1);
                    var result = reopened.ApplyRewardForAccount("alpha", 1, "end", match, "match_minor_victory", 1);
                    Check(hull.MatchExperience == 21 && occupant.MatchExperience == 32 && result.Experience == 36,
                        "Vehicle, occupant and result modifier did not accumulate independently");
                }, FragoCapability, capability).GetAwaiter().GetResult();
            }
        }
        finally { settings.MagProtocolVersion = previous; }
    });
}
