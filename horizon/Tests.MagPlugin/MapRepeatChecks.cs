using System.Reflection;
using System.Text.Json;
using System.Text.Json.Nodes;
using RT.Models.MAG;
using Server.Medius;

// Not giving a player the same map twice in a row. Invented accounts, profile ids and queues against a
// scripted worker in a temporary store; no game data, worker process or network service.
internal static partial class LeadershipProgressionChecks
{
    // One home map per faction in a mode, each attacked by both other factions.
    static MagMatchProfile[] HomeMaps(int mode) => (from defender in new byte[] { 0, 1, 2 } from attacker in new byte[] { 0, 1, 2 }
        where attacker != defender
        select new MagMatchProfile($"synthetic-{mode}-{attacker}-{defender}", mode, attacker, defender, 16, 8, BotFillTotal: 16)).ToArray();

    static MagMatchProfile[] ThreeFactionMaps(params string[] ids) => ids.Select((id, i) =>
        MagMatchProfile.ThreeFactions(id, new byte[] { 0, 1, 2 }, (byte)(i % 3), 24, 8, botFillTotal: 24)).ToArray();

    // Every match the draws can produce, each with the bounds it was drawn from.
    static List<(MagFactionSelection Match, string Bounds)> Outcomes(MagQueuedHuman[] queue, MagMatchProfile[] rows,
        IReadOnlyDictionary<string, string> last, bool preferQueued = true, string pin = null, int maximum = 64)
    {
        var found = new List<(MagFactionSelection, string)>();
        void Explore(int[] prefix)
        {
            var bounds = new List<int>();
            var match = MagFactionMatchmaking.Select(queue, rows, 1, maximum, rows[0].ThreeFaction ? new[] { 0, 0, 0 } : new[] { 0, 0 },
                bound => { bounds.Add(bound); return bounds.Count <= prefix.Length ? prefix[bounds.Count - 1] : 0; }, preferQueued, pin, last);
            if (bounds.Count > prefix.Length)
                for (int value = 0; value < bounds[prefix.Length]; value++) Explore(prefix.Append(value).ToArray());
            else found.Add((match, string.Join(",", bounds)));
        }
        Explore(Array.Empty<int>());
        return found;
    }

    static Dictionary<string, string> Last(params (string Ticket, string Map)[] entries) => entries.ToDictionary(e => e.Ticket, e => e.Map);

    static string[] Ids(IEnumerable<(MagFactionSelection Match, string Bounds)> outcomes) =>
        outcomes.Select(outcome => outcome.Match.Profile.ProfileId).Distinct().OrderBy(id => id, StringComparer.Ordinal).ToArray();

    public static void MapRepeatHistory()
    {
        var history = new MagMapHistory(2);
        Check(history.LastMap("alpha") == null && history.LastMap(null) == null, "An empty history named a map");
        history.Record("alpha", "one"); history.Record("bravo", "one"); history.Record("alpha", "two");
        Check(history.LastMap("alpha") == "two" && history.LastMap("bravo") == "one" && history.Count == 2, "The last map was not replaced");
        // Past the bound the account recorded longest ago (bravo, since alpha played again) is forgotten.
        history.Record("charlie", "three");
        Check(history.Count == 2 && history.LastMap("bravo") == null && history.LastMap("alpha") == "two" && history.LastMap("charlie") == "three",
            "The history is not bounded to the most recent accounts");

        foreach (var (value, on) in new[] { (null, true), ("", true), ("1", true), ("0", false) })
            Check(MagV212Switch.OnUnlessZero(MagMapHistory.Variable, name => name == "MAG_V212_AVOID_MAP_REPEATS" ? value : null) == on,
                $"The switch read {value ?? "unset"} wrongly");
        try { MagV212Switch.OnUnlessZero(MagMapHistory.Variable, _ => "off"); throw new Exception("An unknown switch value was accepted"); }
        catch (InvalidDataException) { }
    }

    public static void MapRepeatMapIdentity()
    {
        // The defender's home map is one map for both attackers, a different one per defender and mode.
        var rows = HomeMaps(0).Concat(HomeMaps(1)).ToArray();
        var keys = MagFactionMatchmaking.MapKeys(rows);
        Check(rows.All(a => rows.All(b => keys[a.ProfileId] == keys[b.ProfileId] ==
            (a.GameType == b.GameType && a.DefendingFaction == b.DefendingFaction))), "Home maps were not told apart by mode and defender");
        // Two maps for the same pairs, listed map by map: each keeps one key across its attackers.
        var twice = HomeMaps(0).Concat(HomeMaps(0).Select(row => row with { ProfileId = row.ProfileId + "-second" })).ToArray();
        keys = MagFactionMatchmaking.MapKeys(twice);
        Check(keys["synthetic-0-0-2"] == keys["synthetic-0-1-2"] && keys["synthetic-0-0-2-second"] == keys["synthetic-0-1-2-second"] &&
            keys["synthetic-0-0-2"] != keys["synthetic-0-0-2-second"] && keys.Values.Distinct().Count() == 6,
            "Two maps with the same faction pairs share a key");
        // Three-faction rows are one map each, even with the same home faction.
        var three = new[] { "one", "two" }.Select(id => ThreeFactionMaps(id)[0]).ToArray();
        Check(MagFactionMatchmaking.MapKeys(three).Values.Distinct().Count() == 2, "Two three-faction maps share a key");
    }

    public static void MapRepeatSelection()
    {
        // Every two-team mode and faction, from every last map: never that map again, and every other map stays possible.
        foreach (int mode in new[] { 0, 1, 2, MagMatchProfile.InterdictionGameType })
        {
            var rows = HomeMaps(mode); var keys = MagFactionMatchmaking.MapKeys(rows);
            foreach (byte faction in new byte[] { 0, 1, 2 })
            {
                var solo = new[] { new MagQueuedHuman("solo", mode, faction, 1) };
                var usual = Outcomes(solo, rows, null);
                Check(usual.Select(o => keys[o.Match.Profile.ProfileId]).Distinct().Count() == 3 && usual.All(o => o.Bounds == "2,2"),
                    "The ordinary draws changed");
                Check(usual.Select(o => (o.Match.Profile, o.Bounds)).SequenceEqual(Outcomes(solo, rows, Last()).Select(o => (o.Match.Profile, o.Bounds))),
                    "A player without a last map was matched differently");
                foreach (string map in keys.Values.Distinct())
                {
                    var next = Outcomes(solo, rows, Last(("solo", map))).Select(o => keys[o.Match.Profile.ProfileId]).Distinct().ToArray();
                    Check(!next.Contains(map) && next.Length == 2, $"mode {mode} faction {faction}: {map} led to {string.Join(" ", next)}");
                }
                // The last map of another mode never narrows this one.
                Check(Outcomes(solo, rows, Last(("solo", "9:home0:0"))).Count == usual.Count, "Another mode's map narrowed the choice");
            }
        }

        // Escalation: three maps, and the others being seated narrow the rest.
        var maps = ThreeFactionMaps("esc-a", "esc-b", "esc-c"); var mapKeys = MagFactionMatchmaking.MapKeys(maps);
        MagQueuedHuman Esc(string id, byte faction, long order) => new(id, MagMatchProfile.EscalationGameType, faction, order);
        var trio = new[] { Esc("oldest", 0, 1), Esc("second", 1, 2), Esc("third", 1, 3) };
        Check(Ids(Outcomes(trio, maps, null)).Length == 3 && Ids(Outcomes(trio, maps, Last())).Length == 3, "Escalation lost a map");
        Check(Ids(Outcomes(trio, maps, Last(("oldest", mapKeys["esc-a"])))).SequenceEqual(new[] { "esc-b", "esc-c" }), "Escalation repeated a map");
        Check(Ids(Outcomes(trio, maps, Last(("oldest", mapKeys["esc-a"]), ("second", mapKeys["esc-b"])))).SequenceEqual(new[] { "esc-c" }),
            "A map that suits everyone was not preferred");
        // No map suits everyone: the oldest human's comes first, then the fewest others.
        Check(Ids(Outcomes(trio, maps, Last(("oldest", mapKeys["esc-a"]), ("second", mapKeys["esc-b"]), ("third", mapKeys["esc-c"]))))
            .SequenceEqual(new[] { "esc-b", "esc-c" }), "The oldest human's last map was repeated for the others");
        var four = trio.Append(Esc("fourth", 2, 4)).ToArray();
        Check(Ids(Outcomes(four, maps, Last(("oldest", mapKeys["esc-a"]), ("second", mapKeys["esc-b"]), ("third", mapKeys["esc-b"]),
            ("fourth", mapKeys["esc-c"])))).SequenceEqual(new[] { "esc-c" }), "More of the others repeated a map than needed");

        // Every candidate repeats: the match forms anyway, with the ordinary draws.
        var single = maps.Take(1).ToArray();
        Check(Outcomes(trio, single, Last(("oldest", mapKeys["esc-a"]))).Single().Match.Players.Count == 3, "An unavoidable repeat refused the match");
        var home2 = HomeMaps(0).Where(row => row.DefendingFaction == 2).ToArray();
        var sver = new[] { new MagQueuedHuman("solo", 0, 2, 1) };
        Check(Ids(Outcomes(sver, home2, Last(("solo", "0:home2:0")))).Length == 2, "An unavoidable repeat narrowed the attackers");
    }

    public static void MapRepeatLimits()
    {
        var rows = HomeMaps(0); var keys = MagFactionMatchmaking.MapKeys(rows);
        // S.V.E.R. last played Valor's home; Valor has a human waiting, Raven has none. The humans meet, on the other map of that pair.
        var queue = new[] { new MagQueuedHuman("sver", 0, 2, 1), new MagQueuedHuman("valor", 0, 0, 2) };
        var met = Outcomes(queue, rows, Last(("sver", keys["synthetic-0-2-0"])));
        Check(Ids(met).SequenceEqual(new[] { "synthetic-0-0-2" }) && met.All(o => o.Match.Players.Count == 2), "The waiting faction or the fresh map was lost");
        // Only the repeated map serves that pair: the humans still meet.
        var onlyRepeat = rows.Where(row => row.ProfileId != "synthetic-0-0-2").ToArray();
        met = Outcomes(queue, onlyRepeat, Last(("sver", keys["synthetic-0-2-0"])));
        Check(Ids(met).SequenceEqual(new[] { "synthetic-0-2-0" }) && met.All(o => o.Match.Players.Count == 2),
            "Avoiding a repeat beat a faction with humans waiting");
        // The same without the queued-opponent preference: the drawn match may not seat fewer humans for its map.
        Check(Outcomes(queue, onlyRepeat, Last(("sver", keys["synthetic-0-2-0"])), preferQueued: false).Any(o => o.Match.Players.Count == 2),
            "The ordinary draw could no longer seat both humans");
        // A development pin wins over a repeat.
        Check(Ids(Outcomes(queue, rows, Last(("sver", keys["synthetic-0-2-0"])), pin: "synthetic-0-2-0")).SequenceEqual(new[] { "synthetic-0-2-0" }),
            "A development pin lost to map history");

        // Two maps for the same ordered pair. Off: the first supplied row, as before. On: both are played, and never twice in a row.
        var twice = rows.Concat(rows.Select(row => row with { ProfileId = row.ProfileId + "-second" })).ToArray();
        keys = MagFactionMatchmaking.MapKeys(twice);
        var valor = new[] { new MagQueuedHuman("valor", 0, 0, 1) };
        Check(Ids(Outcomes(valor, twice, null)).All(id => !id.EndsWith("-second")), "The switched-off choice among same-pair rows changed");
        Check(Ids(Outcomes(valor, twice, Last())).Length == 8, "A second map with the same factions is never played");
        foreach (string map in keys.Values.Distinct())
        {
            var next = Outcomes(valor, twice, Last(("valor", map))).Select(o => keys[o.Match.Profile.ProfileId]).Distinct().ToArray();
            Check(next.Length == 5 && !next.Contains(map), "Same-pair maps repeated or were lost");
        }
        // A fresh map that seats fewer humans is not taken: nobody waits longer for it.
        var three = ThreeFactionMaps("esc-a", "esc-b"); three[1] = three[1] with { MaximumPlayers = 3, TeamCapacity = 1, BotFillTotal = 3 };
        var pair = new[] { new MagQueuedHuman("one", 4, 0, 1), new MagQueuedHuman("two", 4, 0, 2) };
        var lastA = Last(("one", MagFactionMatchmaking.MapKeys(three)["esc-a"]));
        Check(Outcomes(pair, three, lastA).Select(o => o.Bounds).Distinct().SequenceEqual(new[] { "2" }), "A smaller world was forced to avoid a repeat");
    }

    // Two maps for Valor: S.V.E.R.'s home and its own.
    static readonly (string Id, byte Attacker, byte Defender)[] RepeatRows = { ("synthetic-home2", 0, 2), ("synthetic-home0", 2, 0) };

    static FixtureBridge RepeatWorker((string Id, byte Attacker, byte Defender)[] rows) => new(new[] { "match_profiles_v1", "bot_fill_v1" })
    {
        CustomizeReply = (request, response) =>
        {
            string op = request["op"]!.GetValue<string>();
            if (op == "hello") response["match_profiles"] = new JsonArray(rows.Select(row => (JsonNode)new JsonObject {
                ["profile_id"] = row.Id, ["game_type"] = 0, ["attacking_faction"] = row.Attacker, ["defending_faction"] = row.Defender,
                ["maximum_players"] = 64, ["team_capacity"] = 32, ["bot_fill_total"] = 16 }).ToArray());
            if (op == "select_match_profile")
            {
                var row = rows.Single(row => row.Id == request["profile_id"]!.GetValue<string>());
                response["selected_match"] = new JsonObject { ["formation_id"] = request["formation_id"]!.DeepClone(),
                    ["profile_id"] = row.Id, ["game_type"] = 0, ["attacking_faction"] = row.Attacker, ["defending_faction"] = row.Defender };
            }
            return response;
        }
    };

    /// <summary>Real local worlds sharing one history: a lone player alternates between two maps, a late joiner
    /// enters the running match whatever its map and has it remembered, and a world with one map never waits.</summary>
    public static void MapRepeatWorlds() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter())
            { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        foreach (string account in new[] { "alpha", "bravo" })
            Check(store.CreateForAccount(new MagCreateCharacterRequest { AccountName = account, Faction = 0, UniverseId = 26,
                NpId = new byte[36] }, account).Result == MagNetResult.Success, "Synthetic character creation failed");

        // One match on a fresh world: the players join one after the other; returns the one selected profile.
        async Task<string> Match(MagMapHistory history, (string, byte, byte)[] rows, params string[] accounts)
        {
            await using var worker = RepeatWorker(rows);
            await using var host = new LocalDmeHost(worker.Client, store);
            host.AvoidMapRepeats(history);
            var hello = await worker.Client.RequestHelloAsync(new { v = 2, request_id = "synthetic-hello", op = "hello" });
            typeof(LocalDmeHost).GetMethod("InitializeGameplayHello", HostInternals)!.Invoke(host, new object[] { hello });
            MakeAdmissible(host);
            int transaction = 300;
            foreach (string account in accounts)
            {
                var reply = new TaskCompletionSource<MagJoinGameResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
                host.QueueJoin(MakeSession(store, 20231, account, store.ReadForAccount(account).Single().Id),
                    new MagRetailJoinGameRequest { TransactionId = transaction++, Preference = 1, Value = 0 },
                    message => { if (message is MagJoinGameResponse joined) reply.TrySetResult(joined); }, () => true);
                // A pump still finishing the previous join leaves this one for the world's next tick.
                while (!reply.Task.IsCompleted)
                {
                    typeof(LocalDmeHost).GetMethod("StartMatchmakingPump", HostInternals)!.Invoke(host, null);
                    if (await Task.WhenAny(reply.Task, Task.Delay(20)) == reply.Task) break;
                }
                Check((await reply.Task.WaitAsync(AdmissionTimeout)).Result == 0, $"{account} was refused");
            }
            return worker.Requests.Where(request => request["op"]!.GetValue<string>() == "select_match_profile")
                .Select(request => request["profile_id"]!.GetValue<string>()).Single();
        }

        WithMainWorldSettings(1793, null, () =>
        {
            async Task Run()
            {
                var history = new MagMapHistory();
                string previous = await Match(history, RepeatRows, "alpha");
                for (int i = 0; i < 8; i++)
                {
                    string next = await Match(history, RepeatRows, "alpha");
                    Check(next != previous, $"alpha got {next} twice in a row");
                    previous = next;
                }
                // bravo last played the map alpha's match forms on, and still joins it late; nothing is formed again.
                string other = RepeatRows.Single(row => row.Id != previous).Id;
                string otherKey = other == "synthetic-home2" ? "0:home2:0" : "0:home0:0";
                history.Record("bravo", otherKey);
                Check(await Match(history, RepeatRows, "alpha", "bravo") == other, "A late joiner changed the running match");
                Check(history.LastMap("alpha") == otherKey && history.LastMap("bravo") == otherKey, "An admitted player's map was not remembered");
                Check(await Match(history, RepeatRows, "bravo") == previous, "A late joiner's map was repeated in the next match");
                // One map only: every match still forms.
                var one = RepeatRows.Take(1).ToArray();
                for (int i = 0; i < 2; i++) Check(await Match(history, one, "alpha") == "synthetic-home2", "A one-map world refused a repeat");
                // Switched off: matches form and nothing is remembered.
                await Match(null, RepeatRows, "alpha");
                Check(history.LastMap("alpha") == "0:home2:0", "A world without the feature changed the history");
            }
            Run().GetAwaiter().GetResult();
        });
    });
}
