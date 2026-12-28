using System.Text.Json.Nodes;
using Server.Medius;

// After a database stall a worker holds more rewards than one reply lists. The host asks for the next list
// as soon as it settled something from a full one, and waits a second after a failure or without progress.
static class RewardDrainChecks
{
    public static void Backlog() => LeadershipProgressionChecks.RewardBacklogDrainsWithoutPauses();
    public static void Pauses() => LeadershipProgressionChecks.RewardBacklogPausesAfterAFailure();
}

internal static partial class LeadershipProgressionChecks
{
    static readonly string[] Cohorts = { "independent_match_cohorts_v1" };

    /// <summary>One world tick and the settlement it starts. True when it asked the worker for its rewards.</summary>
    static async Task<bool> SettleOnce(LocalDmeHost host, FixtureBridge bridge)
    {
        int Hellos() => bridge.Requests.Count(r => r["op"]!.GetValue<string>() == "hello");
        int before = Hellos();
        await (Task)typeof(LocalDmeHost).GetMethod("MaintainWorldAsync", HostInternals)!.Invoke(host, null)!;
        await ((Task)typeof(LocalDmeHost).GetField("_receiptWorker", HostInternals)!.GetValue(host)!).WaitAsync(TimeSpan.FromSeconds(30));
        return Hellos() > before;
    }
    static bool AsksAtOnce(LocalDmeHost host) =>
        (DateTime)typeof(LocalDmeHost).GetField("_nextRewardPoll", HostInternals)!.GetValue(host)! == DateTime.MinValue;
    /// <summary>What a reply that lists rewards does, with the second since the last poll already over.</summary>
    static void NoticeRewards(LocalDmeHost host)
    {
        typeof(LocalDmeHost).GetField("_nextRewardPoll", HostInternals)!.SetValue(host, DateTime.MinValue);
        typeof(LocalDmeHost).GetField("_nextRefusedRewardTry", HostInternals)!.SetValue(host, DateTime.MinValue);
        typeof(LocalDmeHost).GetField("_rewardRetry", HostInternals)!.SetValue(host, true);
    }
    static async Task<JsonObject> JoinFor(LocalDmeHost host, FixtureBridge bridge, LocalCharacterStore store, string account)
    {
        Check((await BeginJoin(host, MakeSession(store, 20231, account, Character(store, account))).WaitAsync(AdmissionTimeout)).Result == 0,
            "Synthetic admission failed");
        return bridge.Latest("reserve");
    }

    public static void RewardBacklogDrainsWithoutPauses()
    {
        WithRewardOutbox(async (host, bridge, outbox, store) =>
        {
            var visit = await JoinFor(host, bridge, store, "alpha");
            int before = Experience(store, "alpha");
            outbox.Add(visit, "alpha", Character(store, "alpha"), "synthetic-single");
            NoticeRewards(host);
            Check(await SettleOnce(host, bridge) && outbox.Count == 0, "A single reward was not settled");
            int each = Experience(store, "alpha") - before;
            Check(!AsksAtOnce(host), "An ordinary reward shortened the pause");

            for (int i = 0; i < 100; i++) outbox.Add(visit, "alpha", Character(store, "alpha"), $"synthetic-backlog-{i}");
            NoticeRewards(host);
            foreach (int left in new[] { 68, 36, 4 })
            {
                Check(await SettleOnce(host, bridge) && outbox.Count == left, $"Expected {left} rewards to be left, not {outbox.Count}");
                Check(AsksAtOnce(host), $"The next list had to wait with {left} rewards left");
            }
            Check(await SettleOnce(host, bridge) && outbox.Count == 0, "The last, shorter list was not settled");
            Check(!AsksAtOnce(host) && !await SettleOnce(host, bridge), "The worker was asked again with nothing left");
            Check(Experience(store, "alpha") == before + 101 * each, "A reward was lost or credited twice");
        }, Cohorts);
        // A worker without separate match cohorts is settled within the world tick, which must not lose its pause.
        WithRewardOutbox(async (host, bridge, outbox, store) =>
        {
            var visit = await JoinFor(host, bridge, store, "alpha");
            for (int i = 0; i < 40; i++) outbox.Add(visit, "alpha", Character(store, "alpha"), $"synthetic-older-{i}");
            NoticeRewards(host);
            Check(await SettleOnce(host, bridge) && outbox.Count == 8, "An older worker's rewards were not settled");
            Check(!AsksAtOnce(host), "An older worker's backlog took over the world tick");
            NoticeRewards(host);
            Check(await SettleOnce(host, bridge) && outbox.Count == 0, "An older worker's last rewards were not settled");
        });
    }

    public static void RewardBacklogPausesAfterAFailure() => WithRewardOutbox(async (host, bridge, outbox, store) =>
    {
        var visit = await JoinFor(host, bridge, store, "alpha");
        uint alpha = Character(store, "alpha");
        void Fill(string name) { for (int i = 0; i < 40; i++) outbox.Add(visit, "alpha", alpha, $"synthetic-{name}-{i}"); }

        int each = -Experience(store, "alpha");
        outbox.Add(visit, "alpha", alpha, "synthetic-single");
        NoticeRewards(host);
        Check(await SettleOnce(host, bridge) && outbox.Count == 0, "A single reward was not settled");
        each += Experience(store, "alpha");

        // The database fails on the first reward, then answers again.
        Fill("failing");
        var database = (LocalCharacterStore)typeof(LocalDmeHost).GetField("_store", HostInternals)!.GetValue(host)!;
        string path = (string)typeof(LocalCharacterStore).GetField("_path", HostInternals)!.GetValue(database)!;
        string aside = path + ".aside";
        File.Move(path, aside);
        Directory.CreateDirectory(path);
        NoticeRewards(host);
        Check(await SettleOnce(host, bridge) && outbox.Count == 40, "A reward was settled without a store");
        Check(!AsksAtOnce(host), "A failing store was asked again without a pause");
        Directory.Delete(path);
        File.Move(aside, path);
        NoticeRewards(host);
        Check(await SettleOnce(host, bridge) && outbox.Count == 8 && AsksAtOnce(host), "The backlog did not go on after the failure");
        Check(await SettleOnce(host, bridge) && outbox.Count == 0, "The rewards after a failure were not all settled");

        // The worker takes the confirmations but keeps offering the same rewards.
        Fill("repeated");
        outbox.KeepsCommitted = true;
        NoticeRewards(host);
        Check(await SettleOnce(host, bridge) && outbox.Count == 40, "The synthetic worker forgot its rewards");
        Check(!AsksAtOnce(host), "A worker that keeps offering the same rewards was asked again without a pause");
        outbox.KeepsCommitted = false;
        int credited = Experience(store, "alpha");
        NoticeRewards(host);
        Check(await SettleOnce(host, bridge) && Experience(store, "alpha") == credited && AsksAtOnce(host),
            "Rewards that were already stored were credited again or held up the rest");
        Check(await SettleOnce(host, bridge) && outbox.Count == 0, "The repeated rewards were not all settled");

        // One confirmation of a full list gets no answer, in the middle or at the end. All of it is stored, and
        // the other answers offer new rewards, but a worker that stops answering gets its second.
        foreach (int lost in new[] { 10, 31 })
        {
            credited = Experience(store, "alpha");
            Fill($"unanswered-{lost}");
            outbox.LosesAnswerFor = $"synthetic-unanswered-{lost}-{lost}";
            NoticeRewards(host);
            Check(await SettleOnce(host, bridge) && outbox.Count == 8, "A lost answer held up the other rewards");
            Check(!AsksAtOnce(host), $"The worker was asked again without a pause after no answer to reward {lost}");
            NoticeRewards(host);
            Check(await SettleOnce(host, bridge) && outbox.Count == 0 && Experience(store, "alpha") == credited + 40 * each,
                "A reward without an answer was lost or credited twice");
        }

        // The store refuses one reward for good: this match already has its result.
        outbox.Add(visit, "alpha", alpha, "synthetic-result", "match_minor_defeat");
        Fill("refused");
        NoticeRewards(host);
        Check(await SettleOnce(host, bridge) && outbox.Count == 40, "Exactly the match result should have been settled");
        Check(AsksAtOnce(host) && await SettleOnce(host, bridge) && outbox.Count == 40 && !AsksAtOnce(host),
            "A list without anything to settle was asked for again without a pause");
    }, Cohorts);
}
