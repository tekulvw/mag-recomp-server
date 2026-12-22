using System.Collections.Concurrent;
using System.Text.Json.Nodes;
using RT.Models.MAG;
using Server.Medius;

// Synthetic 2.12 Multiqueue joins: a mask that names several modes becomes a join for one of them.
internal static partial class LeadershipProgressionChecks
{
    const int Sabotage = 0, Acquisition = 1, Domination = 2, Suppression = 3;
    static MagModeOffer Open(int humans = 0, bool starts = true) => new(MagModeAvailability.Open, humans, starts);
    static readonly MagModeOffer NoWorld = new(MagModeAvailability.NotServed), NoFaction = new(MagModeAvailability.FactionNotServed),
        Down = new(MagModeAvailability.Unavailable);

    /// <summary>Which mode a mask chooses, and the refusal when none is eligible.</summary>
    public static void MultiqueueChoice()
    {
        // Offers and ownership by lobby game type; the draw returns a fixed index.
        MagV212Multiqueue.Choice Choose(uint mask, Dictionary<int, MagModeOffer> offers, int draw = 0, params int[] missing) =>
            MagV212Multiqueue.Choose(MagV212Multiqueue.Requested(mask, type => offers.GetValueOrDefault(type, NoWorld), type => !missing.Contains(type)), _ => draw);
        string Chosen(uint mask, Dictionary<int, MagModeOffer> offers, int draw = 0, params int[] missing) => Choose(mask, offers, draw, missing).Chosen?.Name;
        MagJoinResult212 Refused(uint mask, Dictionary<int, MagModeOffer> offers, params int[] missing)
        {
            var choice = Choose(mask, offers, 0, missing);
            Check(choice.Chosen == null && choice.Join == null, $"Mask 0x{mask:x} chose a mode");
            return choice.Refusal;
        }
        var all = new Dictionary<int, MagModeOffer> { [Sabotage] = Open(), [Acquisition] = Open(), [Domination] = Open(),
            [MagMatchProfile.EscalationGameType] = Open(), [MagMatchProfile.InterdictionGameType] = Open() };

        // Equal modes are drawn, each reachable, and only from the ones requested.
        var names = Enumerable.Range(0, 5).Select(draw => Chosen(0x1f, all, draw)).ToArray();
        Check(names.SequenceEqual(new[] { "Sabotage", "Escalation", "Acquisition", "Interdiction", "Domination" }), "Equal modes: " + string.Join(",", names));
        Check(Chosen(0x14, all) == "Acquisition" && Chosen(0x14, all, 1) == "Domination", "An unrequested mode was drawn");
        int bound = 0;
        MagV212Multiqueue.Choose(MagV212Multiqueue.Requested(0x7f, type => all.GetValueOrDefault(type, NoWorld), _ => true), n => { bound = n; return 0; });
        Check(bound == 5, "The draw did not cover exactly the eligible modes: " + bound);

        // Humans first (the most of them), then a mode that starts at once, then one that must wait.
        var some = new Dictionary<int, MagModeOffer>(all) { [Domination] = Open(1), [Acquisition] = Open(3) };
        Check(Chosen(0x1f, some) == "Acquisition" && Chosen(0x13, some) == "Domination", "Humans were not preferred");
        Check(Chosen(0x11, new(all) { [Domination] = Open(1, starts: false) }) == "Domination", "A waiting human was not preferred over an empty mode");
        Check(Chosen(0x14, new(all) { [Acquisition] = Open(4, starts: false), [Domination] = Open(1) }) == "Domination", "A match that starts at once was not preferred");
        Check(Chosen(0x11, new(all) { [Sabotage] = Open(0, starts: false) }) == "Domination", "A mode that cannot start alone was preferred over one that can");

        // Closed, unserved, down and unowned modes are skipped.
        Check(Chosen(0x31, all, 1) == "Domination" && Chosen(0x61, all) == "Sabotage", "Suppression or Training was chosen");
        Check(Chosen(0x18, new(all) { [Domination] = NoFaction }) == "Interdiction" && Chosen(0x18, new(all) { [Domination] = Down }) == "Interdiction" &&
            Chosen(0x0a, all, 0, MagMatchProfile.EscalationGameType) == "Interdiction", "An ineligible mode was chosen");

        // None eligible: the pack, then the faction, then the disabled queue; never "full".
        var none = new Dictionary<int, MagModeOffer>(all) { [Sabotage] = Down, [Acquisition] = NoFaction };
        Check(Refused(0x61, none) == MagJoinResult212.QueueDisabled && Refused(0x24, none) == MagJoinResult212.FactionNotSupported &&
            Refused(0x27, none, MagMatchProfile.EscalationGameType) == MagJoinResult212.ContentRequired &&
            Refused(0xffffff80, all) == MagJoinResult212.QueueDisabled, "Refusal is not the most useful code");
        // A pack the player lacks is not asked for when its mode could not be joined anyway.
        Check(Refused(0x22, new(all) { [MagMatchProfile.EscalationGameType] = Down }, MagMatchProfile.EscalationGameType) == MagJoinResult212.QueueDisabled,
            "A pack was asked for while its world is down");
        Check(Choose(0x23, new(all) { [Sabotage] = Open(2) }, 0, MagMatchProfile.EscalationGameType).LogLine ==
            "MAG 2.12 Multiqueue chose Sabotage from Sabotage(humans=2,starts_now=1) Escalation(ContentRequired) Suppression(QueueDisabled)", "Choice line");
        Check(Choose(0x21, none).LogLine == "MAG 2.12 Multiqueue refused: result=3 from Sabotage(QueueDisabled) Suppression(QueueDisabled)", "Refusal line");

        // Only a join by mode with several bits is a Multiqueue; one mode, a location and the switch leave it alone.
        MagJoinGame212Request Request(uint mask, byte kind = 1) => new() { Kind = kind, Value0 = mask };
        Check(MagV212Multiqueue.Applies(true, Request(0x03)) && !MagV212Multiqueue.Applies(true, Request(0x02)) && !MagV212Multiqueue.Applies(true, Request(0)) &&
            !MagV212Multiqueue.Applies(true, Request(0x03, 2)) && !MagV212Multiqueue.Applies(false, Request(0x03)), "Multiqueue applied to the wrong join");
        bool Enabled(string value) => MagV212Switch.OnUnlessZero(MagV212Multiqueue.Variable, name => name == "MAG_V212_MULTIQUEUE" ? value : null);
        Check(Enabled(null) && Enabled("") && Enabled("1") && !Enabled("0"), "Multiqueue switch values");
        try { Enabled("off"); throw new Exception("Multiqueue switch accepted off"); }
        catch (InvalidDataException) { }
    }

    /// <summary>A lobby with fixed offers: only the Multiqueue reads it.</summary>
    sealed class OfferLobby : IMagGameplayLobby
    {
        public Func<int, byte, MagModeOffer> Offers;
        public byte? Faction = 0;
        public bool UsesFactionMatchmaking => true;
        public bool SupportsLoadoutLayoutChanges => true;
        public MagServerStatusResponse Status(int transactionId) => throw new NotSupportedException();
        public void QueueJoin(MagMlsSession session, MagJoinGameRequest request, Action<MagPluginClientMessage> send, Func<bool> connected, Action<MagCharacterRecord> notify = null) => throw new NotSupportedException();
        public void CancelQueuedJoin(MagMlsSession session) => throw new NotSupportedException();
        public void ArmoryLoadoutCommitted(string account, uint character) => throw new NotSupportedException();
        public Task<MagJoinGameResponse> JoinAsync(MagMlsSession session, MagJoinGameRequest request, Action<MagCharacterRecord> notify = null) => throw new NotSupportedException();
        public MagModeOffer Offer(int gameType, byte faction) => Offers(gameType, faction);
        public byte? SavedFaction(MagMlsSession session) => Faction;
    }

    /// <summary>The session's own Unlocks decide which add-on modes a Multiqueue may choose.</summary>
    public static void MultiqueueOwnership() => Mls212PostLoginChecks.WithProfile(20231, 1793, () =>
    {
        var now = DateTime.UtcNow;
        var registry = new MagLoginRegistry();
        var mls = Mls212PostLoginChecks.Ready(registry, "synthetic212", "synthetic-212-multiqueue", now);
        void Send(byte[] payload, byte plugin = 1) => mls.HandleMany(Mls212PostLoginChecks.Envelope(payload, plugin), now);
        Send(MagMessageCodec.SerializeForProtocol(new MagHello(), 20231, 1793), 0);
        Send(MagMessageCodec.SerializeForProtocol(new MagProtocolInfo { ProtocolVersion = 1793 }, 20231, 1793));
        var lobby = new OfferLobby { Offers = (type, _) => type >= MagMatchProfile.EscalationGameType ? Open(9) : NoWorld };
        var request = new MagJoinGame212Request { TransactionId = 77, Kind = 1, Value0 = 0x0a, Value1 = 5, ClientType = 0, PartyId = 0 };
        MagV212Multiqueue.Choice Resolve(bool guard = true) => MagV212Multiqueue.Resolve(lobby, mls, guard, request, _ => 0);

        Check(Resolve().Chosen.Name == "Escalation", "Unread Unlocks did not leave the add-on modes open");
        Send(MagUnlocks212Codec.Serialize(new[] { 0, 2, 3, 4 }, true, Array.Empty<int>(), new byte[52]));
        var interdiction = Resolve();
        Check(interdiction.Chosen.Name == "Interdiction" && interdiction.Join is { TransactionId: 77, Preference: 1, Value: 5, Value1: 5, ClientType: 0, PartyId: 0 },
            "Multiqueue chose a mode without its pack, or changed the rest of the join");
        Check(Resolve(guard: false).Chosen.Name == "Escalation", "The DLC guard's switch does not reach Multiqueue");
        Send(MagUnlocks212Codec.Serialize(new[] { 2, 3, 4 }, true, Array.Empty<int>(), new byte[52]));
        var refused = Resolve();
        Check(refused.Join == null && refused.Refusal == MagJoinResult212.ContentRequired &&
            Sent212(MagV212Multiqueue.Refusal(77, refused.Refusal)) == 8, "Two unowned modes were not refused for their packs");
        lobby.Faction = null;
        Check(Resolve() is { Join: null, Refusal: MagJoinResult212.Failed }, "A session without a readable character was given a mode");
        // The registry (v1.0) keeps the interface's defaults: it offers nothing.
        IMagGameplayLobby legacy = new DefaultLobby();
        Check(legacy.SavedFaction(mls) == null && legacy.Offer(0, 0).Availability == MagModeAvailability.NotServed, "The default lobby offers a mode");
        registry.Release("synthetic-212-multiqueue");
        return 0;
    });
    sealed class DefaultLobby : IMagGameplayLobby
    {
        public bool UsesFactionMatchmaking => true;
        public bool SupportsLoadoutLayoutChanges => true;
        public MagServerStatusResponse Status(int transactionId) => null;
        public void QueueJoin(MagMlsSession session, MagJoinGameRequest request, Action<MagPluginClientMessage> send, Func<bool> connected, Action<MagCharacterRecord> notify = null) { }
        public void CancelQueuedJoin(MagMlsSession session) { }
        public void ArmoryLoadoutCommitted(string account, uint character) { }
        public Task<MagJoinGameResponse> JoinAsync(MagMlsSession session, MagJoinGameRequest request, Action<MagCharacterRecord> notify = null) => null;
    }

    /// <summary>Real worlds' offers, then a whole Multiqueue: the chosen mode queues, reports in status, is
    /// cancelled without naming a mode, and a running match with a seat is chosen and joined.</summary>
    public static void MultiqueueWorlds() => WithDirectory(directory =>
    {
        var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter()) { ProgressionCatalog = Load(directory, LegacyCatalog()) };
        uint alpha = CreateFaction(store, "alpha", "Alpha", 0), bravo = CreateFaction(store, "bravo", "Bravo", 1),
            charlie = CreateFaction(store, "charlie", "Charlie", 2), delta = CreateFaction(store, "delta", "Delta", 0);
        int previousApp = Server.Medius.Program.Settings.MagApplicationId;
        Server.Medius.Program.Settings.MagApplicationId = 20231;
        try { Run().GetAwaiter().GetResult(); }
        finally { Server.Medius.Program.Settings.MagApplicationId = previousApp; }
        async Task Run()
        {
            await using var worker = new FixtureBridge(Array.Empty<string>())
            {
                CustomizeReply = (request, response) =>
                {
                    if (request["op"]!.GetValue<string>() == "select_match_profile")
                        response["selected_match"] = new JsonObject { ["formation_id"] = request["formation_id"]!.DeepClone(),
                            ["profile_id"] = "synthetic-pair-0", ["game_type"] = 0, ["attacking_faction"] = 0, ["defending_faction"] = 2 };
                    return response;
                }
            };
            var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
            var main = WaitingLocalWorld(store, manager, Sabotage, worker.Client);
            var domination = WaitingLocalWorld(store, manager, Domination);
            await using var worlds = IntentWorlds(main, domination);
            var valor = MakeSession(store, 20231, "alpha", alpha);
            var raven = MakeSession(store, 20231, "bravo", bravo);
            var sver = MakeSession(store, 20231, "charlie", charlie);
            var second = MakeSession(store, 20231, "delta", delta);
            MagV212Multiqueue.Choice Resolve(MagMlsSession session, uint mask, int draw = 0) => MagV212Multiqueue.Resolve(worlds, session, true,
                new MagJoinGame212Request { TransactionId = 90, Kind = 1, Value0 = mask }, _ => draw);
            int Queued(LocalDmeHost host) => host.Status(1).QueueSizes.Sum(n => (int)n);

            // Two-human worlds that serve Valor and S.V.E.R. only.
            Check(worlds.Offer(Sabotage, 0) == Open(0, starts: false) && worlds.Offer(Sabotage, 1) == NoFaction &&
                worlds.Offer(Acquisition, 0) == NoWorld && worlds.Offer(Suppression, 0) == NoWorld, "Empty worlds offer the wrong modes");
            Check(Resolve(raven, 0x11).Refusal == MagJoinResult212.FactionNotSupported && Resolve(valor, 0x24).Refusal == MagJoinResult212.QueueDisabled,
                "A mask with nothing to join was not refused");
            Check(Resolve(valor, 0x31).Chosen.Name == "Sabotage" && Resolve(valor, 0x31, 1).Chosen.Name == "Domination", "Empty modes are not both reachable");

            // The chosen mode queues with updates, status counts it, and a cancel ends it.
            var replies = new ConcurrentQueue<MagPluginClientMessage>();
            worlds.QueueJoin(valor, Resolve(valor, 0x11, 1).Join, replies.Enqueue, () => true);
            Check(Queued(domination) == 1 && Queued(main) == 0 && !replies.OfType<MagJoinGameResponse>().Any() &&
                replies.OfType<MagRetailJoinGameUpdate>().All(update => update.TransactionId == 90 && update.Success), "The chosen mode did not queue alone");
            var status = Mag212LobbyTranslation.ToWire(worlds.Status(1), 32);
            Check(status.Counters2[4 * 3] == 1 && status.Counters2.Sum(n => (int)n) == 1, "Status does not show the chosen mode's queue");
            Check(worlds.Offer(Domination, 2) == Open(1) && worlds.Offer(Domination, 0) == Open(1, starts: false), "A waiting human is not offered");
            Check(Resolve(sver, 0x11).Chosen.Name == "Domination", "The mode where a human waits was not chosen");
            worlds.CancelQueuedJoin(valor);
            Check(Queued(domination) == 0 && worlds.Offer(Domination, 2) == Open(0, starts: false), "Cancel left the chosen mode queued");

            // A match forms on Sabotage; a third human's Multiqueue finds its open seat and joins it.
            var joined = new TaskCompletionSource<MagJoinGameResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
            worlds.QueueJoin(valor, Join(Sabotage, 91), _ => { }, () => true);
            worlds.QueueJoin(sver, Join(Sabotage, 92), message => { if (message is MagJoinGameResponse reply) joined.TrySetResult(reply); }, () => true);
            Check((await joined.Task.WaitAsync(AdmissionTimeout)).Result == 0, "The synthetic match did not form");
            var pump = typeof(LocalDmeHost).GetField("_matchmakingWorker", HostInternals)!;
            await ((Task)pump.GetValue(main)!).WaitAsync(AdmissionTimeout);
            Check(worlds.Offer(Sabotage, 0) == Open(2) && worlds.Offer(Sabotage, 1) == NoFaction, "A running match with a seat is not offered");
            var late = Resolve(second, 0x11, 1);
            Check(late.Chosen.Name == "Sabotage", "The running match was not chosen: " + late.LogLine);
            var admitted = new TaskCompletionSource<MagJoinGameResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
            worlds.QueueJoin(second, late.Join, message => { if (message is MagJoinGameResponse reply) admitted.TrySetResult(reply); }, () => true);
            Check(await admitted.Task.WaitAsync(AdmissionTimeout) is { Result: 0, TransactionId: 90 }, "The chosen running match did not admit the player");

            // Down: the profiles are kept, so the faction answer stays and the rest is unavailable.
            typeof(LocalDmeHost).GetField("_worldStreamHealthy", HostInternals)!.SetValue(domination, false);
            Check(worlds.Offer(Domination, 0) == Down && worlds.Offer(Domination, 1) == NoFaction, "A world that is down offers its mode");
            SetExtraHost(worlds, Domination, null);
            Check(worlds.Offer(Domination, 1) == Down, "A world that has not started is not merely unavailable");
            SetExtraHost(worlds, Domination, domination);
        }
    });
}
