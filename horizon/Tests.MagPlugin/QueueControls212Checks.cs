using RT.Models.MAG;
using Server.Medius;

// Synthetic 2.12 NetMessageQueueControls (0x01FE): the Deploy tiles a client shows as closed.
internal static partial class LeadershipProgressionChecks
{
    static byte[] QueueControlsBytes(uint open) => MagMessageCodec.SerializeForProtocol(MagV212QueueControls.Message(open), 20231, 1793);

    /// <summary>Exact bytes. Each row is 20 unaligned bits: a zero level, the clan flag, then Valor, Raven and S.V.E.R.</summary>
    public static void QueueControlsWire()
    {
        // The type, 16 zero key words and a zero transaction, then the rows and the client's own last three bits.
        byte[] Expected(string body) => new byte[] { 0x01, 0xfe }.Concat(new byte[68]).Concat(Convert.FromHexString(body)).ToArray();
        // Everything open but Suppression, and Interdiction without Raven.
        uint open = 0b000_111_101_111_111_111;
        byte[] wire = QueueControlsBytes(open);
        Check(wire.Length == 86 && wire.SequenceEqual(Expected("0000F0000F0000F0000D0000F00008C0")), "Queue controls bytes: " + Convert.ToHexString(wire[70..]));
        Check(QueueControlsBytes(0).SequenceEqual(Expected("000080000800008000080000800008C0")) && QueueControlsBytes((1u << 18) - 1).SequenceEqual(Expected("0000F0000F0000F0000F0000F0000FC0")),
            "All closed or all open");
        Check(MagV212QueueControls.Closed(open) == "Interdiction(Raven), Suppression" && MagV212QueueControls.Closed((1u << 18) - 1) == "none", "Closed: " + MagV212QueueControls.Closed(open));

        // One bit opens exactly one mode for one faction.
        for (int type = 0; type < 6; type++)
            for (int faction = 0; faction < 3; faction++)
            {
                Check(MagMessageCodec.TryParseForProtocol(QueueControlsBytes(1u << (type * 3 + faction)), 20231, 1793, out var parsed) &&
                    parsed is MagQueueControls212 { TransactionId: 0 } controls && controls.RsaWords.All(word => word == 0) &&
                    controls.ControlFlags.SequenceEqual(new[] { true, true, false }) && controls.Rows.Length == 6 &&
                    controls.Rows.Select((row, index) => (row, index)).All(entry => entry.row.Value == 0 && entry.row.Flags[0] &&
                        Enumerable.Range(0, 3).All(f => entry.row.Flags[1 + f] == (entry.index == type && f == faction))), $"Row {type}, faction {faction}");
            }

        // The client ignores a short message, so no field may go missing; v1.0 has no such message.
        for (int end = 0; end < wire.Length; end++)
            Check(!MagMessageCodec.TryParseForProtocol(wire[..end], 20231, 1793, out _), "Truncated queue controls accepted");
        Check(!MagMessageCodec.TryParseClientForProtocol(wire, 20231, 1793, out _), "Queue controls accepted from a client");
        foreach (Action refused in new Action[] {
            () => MagMessageCodec.SerializeForProtocol(MagV212QueueControls.Message(open), 20231, 1740),
            () => MagMessageCodec.SerializeForProtocol(new MagQueueControls212 { Rows = new MagQueueControl212[5] }, 20231, 1793),
            () => MagMessageCodec.SerializeForProtocol(new MagQueueControls212 { ControlFlags = new bool[2] }, 20231, 1793) })
        {
            try { refused(); }
            catch (ArgumentException) { continue; }
            throw new Exception("Malformed or 1740 queue controls written");
        }
    }

    static readonly IReadOnlyDictionary<int, uint> NoLab = new Dictionary<int, uint>();

    /// <summary>No world or no profile for the faction closes a queue; a world that is down does not.</summary>
    public static void QueueControlsOpen()
    {
        var lobby = new OfferLobby { Offers = (type, faction) => type switch
        {
            Suppression => NoWorld,
            Domination => Down,
            MagMatchProfile.InterdictionGameType => faction == 1 ? NoFaction : Open(),
            _ => Open()
        } };
        Check(MagV212QueueControls.Open(lobby, NoLab) == 0b000_111_101_111_111_111, "Open queues: " + Convert.ToString(MagV212QueueControls.Open(lobby, NoLab), 2));

        // Two real worlds (Sabotage and Domination for Valor and S.V.E.R.), then Domination down and not started.
        WithDirectory(directory =>
        {
            var store = new LocalCharacterStore(Path.Combine(directory, "characters.json"), new IntentFixtureCommitter());
            var manager = new Server.Dme.MediusManager(20231) { LocalOnly = true };
            int previousApp = Server.Medius.Program.Settings.MagApplicationId;
            Server.Medius.Program.Settings.MagApplicationId = 20231;
            var main = WaitingLocalWorld(store, manager, Sabotage);
            var domination = WaitingLocalWorld(store, manager, Domination);
            var worlds = IntentWorlds(main, domination);
            try
            {
                Check(MagV212QueueControls.Open(worlds, NoLab) == 0b000_101_000_000_000_101, "Real worlds' queues");
                foreach (var host in new[] { main, domination })
                    typeof(LocalDmeHost).GetField("_worldStreamHealthy", HostInternals)!.SetValue(host, false);
                Check(MagV212QueueControls.Open(worlds, NoLab) == 0b000_101_000_000_000_101, "A world that went down closed its queue");
                SetExtraHost(worlds, Domination, null);
                Check(MagV212QueueControls.Open(worlds, NoLab) == 0b000_111_000_000_000_101, "A world that has not started closed its queue");
                SetExtraHost(worlds, Domination, domination);
            }
            finally { worlds.DisposeAsync().AsTask().GetAwaiter().GetResult(); Server.Medius.Program.Settings.MagApplicationId = previousApp; }
        });
    }

    public static void QueueControlsTiming()
    {
        var ravenInterdiction = Down;
        var lobby = new OfferLobby { Offers = (type, faction) => type == Suppression ? NoWorld :
            type == MagMatchProfile.InterdictionGameType && faction == 1 ? ravenInterdiction : Open() };
        var controls = new MagV212QueueControls(() => lobby);
        var start = new DateTime(2030, 1, 1, 0, 0, 0, DateTimeKind.Utc);
        DateTime At(double seconds) => start.AddSeconds(seconds);
        const uint Before = 0b000_111_111_111_111_111, After = 0b000_111_101_111_111_111;

        // Nothing before the sign-in; the message with it; one repeat with a later status; then silence.
        var session = new MagV212QueueControls.SessionState();
        Check(controls.StatusRequested(session, At(0), out _) == null, "Sent before the sign-in");
        Check(controls.SignedIn(session, At(1), out uint open) != null && open == Before, "Not sent at sign-in");
        Check(controls.StatusRequested(session, At(2), out _) == null, "Repeated beside the sign-in");
        Check(controls.StatusRequested(session, At(7), out open) != null && open == Before, "Not repeated with a later status");
        for (int second = 8; second < 100; second += 3) Check(controls.StatusRequested(session, At(second), out _) == null, "Sent without a change");

        // A change that does not hold is never sent; one that holds is sent once.
        ravenInterdiction = NoFaction;
        for (int second = 100; second < 140; second += 3) Check(controls.StatusRequested(session, At(second), out _) == null, "Sent an unsettled change");
        ravenInterdiction = Down;
        for (int second = 140; second < 260; second += 3) Check(controls.StatusRequested(session, At(second), out _) == null, "Sent a change that was undone");
        ravenInterdiction = NoFaction;
        var sent = Enumerable.Range(0, 60).Select(i => 260.0 + i * 3).Where(second => controls.StatusRequested(session, At(second), out _) != null).ToArray();
        Check(sent.Length == 1 && sent[0] is >= 320 and <= 335, "A settled change was not sent once: " + string.Join(",", sent));

        // Another sign-in, on this session or a new one, is always answered with the current flags.
        Check(controls.SignedIn(session, At(500), out open) != null && open == After, "A second sign-in was not sent the flags");
        Check(controls.StatusRequested(session, At(506), out _) != null && controls.StatusRequested(session, At(512), out _) == null, "The second sign-in was not repeated once");
        Check(controls.SignedIn(new MagV212QueueControls.SessionState(), At(513), out open) != null && open == After, "A new session was not sent the flags");
    }

    public static void QueueControlsSettings()
    {
        MagV212QueueControls Load(string on, string lab = null, bool local = true) => MagV212QueueControls.FromEnvironment(
            name => name == "MAG_V212_QUEUE_CONTROLS" ? on : name == "MAG_V212_LAB_QUEUE_FLAGS" ? lab : null, local, () => new OfferLobby { Offers = (_, _) => NoWorld });
        Check(Load(null) != null && Load("") != null && Load("1") != null && Load("0") == null && Load(null, local: false) == null, "Queue controls switch");
        foreach (var (on, lab, local) in new[] { ("off", null, true), ("0", "suppression=111", true), (null, "suppression=111", false), (null, "suppression", true),
            (null, "training=111", true), (null, "suppression=11", true), (null, "suppression=112", true), (null, "suppression=111,Suppression=000", true) })
        {
            try { Load(on, lab, local); }
            catch (InvalidDataException) { continue; }
            throw new Exception($"Queue controls accepted {on}/{lab}/{local}");
        }
        // The lever replaces the named rows only, in Valor, Raven, S.V.E.R. order.
        Load(null, " Suppression=111, interdiction=100 ").SignedIn(new MagV212QueueControls.SessionState(), DateTime.UtcNow, out uint open);
        Check(open == 0b111_000_001_000_000_000, "Lab flags: " + Convert.ToString(open, 2));
        Load(null).SignedIn(new MagV212QueueControls.SessionState(), DateTime.UtcNow, out open);
        Check(open == 0, "The lever is on by default");
        var all = new OfferLobby { Offers = (_, _) => Open() };
        Check(MagV212QueueControls.Open(all, MagV212QueueControls.ParseLab("sabotage=000")) == 0b111_111_111_111_111_000, "The lever cannot close a queue");
    }
}
