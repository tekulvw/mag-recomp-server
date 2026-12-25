using System;
using System.Collections.Generic;
using System.Linq;
using Server.Medius;

// Invented queue identities and profiles only; no accounts or live service.
internal static class FactionMatchmakingChecks
{
    static void Check(bool condition, string message)
    {
        if (!condition) throw new Exception(message);
    }
    static void Throws<T>(Action action) where T : Exception
    {
        try { action(); }
        catch (T) { return; }
        throw new Exception("Expected " + typeof(T).Name);
    }
    static MagMatchProfile Profile(byte attacker, byte defender, int mode = 0,
        int maximum = 64, int team = 32) =>
        new MagMatchProfile($"invented-{mode}-{attacker}-{defender}", mode, attacker, defender, maximum, team);
    static MagQueuedHuman Human(string id, byte faction, long order, int mode = 0) =>
        new MagQueuedHuman(id, mode, faction, order);
    static MagMatchProfile[] Profiles() => (from mode in new[] { 0, 1, 2 }
        from attacker in new byte[] { 0, 1, 2 }
        from defender in new byte[] { 0, 1, 2 }
        where attacker != defender select Profile(attacker, defender, mode)).ToArray();

    public static void Run()
    {
        // An infeasible oldest ticket must not block the oldest feasible faction.
        var waiting = new[] { Human("blocked-mode", 0, 0, 1), Human("eligible-oldest", 1, 10),
            Human("third-faction", 2, 11), Human("opponent", 0, 12) };
        var snapshot = waiting.ToArray();
        var draws = new Queue<int>(new[] { 0, 1 });
        var bounds = new List<int>();
        var selected = MagFactionMatchmaking.Select(waiting, Profiles(), 1, 64, new[] { 0, 0 },
            count => { bounds.Add(count); return draws.Dequeue(); });
        Check(selected != null && selected.Profile.GameType == 0 &&
            selected.Profile.AttackingFaction == 0 && selected.Profile.DefendingFaction == 1,
            "Oldest feasible faction, opponent and role draws must determine match");
        Check(bounds.SequenceEqual(new[] { 2, 2 }), "Draw distinct opponents then feasible roles");
        Check(selected.Players.Select(p => p.TicketId).OrderBy(x => x).SequenceEqual(new[] { "eligible-oldest", "opponent" }),
            "Other faction and mode must stay outside cohort");
        Check(waiting.SequenceEqual(snapshot), "Planner changed caller queue");

        // Every saved faction may be oldest, attack, or defend in each mode.
        foreach (int mode in new[] { 0, 1, 2 })
        foreach (byte oldest in new byte[] { 0, 1, 2 })
        foreach (int opponentDraw in new[] { 0, 1 })
        foreach (int roleDraw in new[] { 0, 1 })
        {
            var queue = new[] { Human("oldest", oldest, 0, mode), Human("zero", 0, 1, mode),
                Human("one", 1, 2, mode), Human("two", 2, 3, mode) };
            var eligibleOpponents = new byte[] { 0, 1, 2 }.Where(f => f != oldest).ToArray();
            int call = 0;
            var result = MagFactionMatchmaking.Select(queue, Profiles(), 2, 64, new[] { 1, 1 },
                count => call++ == 0 ? opponentDraw : roleDraw);
            byte opponent = eligibleOpponents[opponentDraw];
            Check(result != null && result.Profile.GameType == mode &&
                result.Profile.AttackingFaction == (roleDraw == 0 ? oldest : opponent) &&
                result.Profile.DefendingFaction == (roleDraw == 0 ? opponent : oldest), "Faction or role permutation lost");
            Check(result.Players.Any(p => p.TicketId == "oldest") && result.Players.All(p =>
                p.GameType == mode && (p.Faction == oldest || p.Faction == opponent)), "Selected cohort changed saved identity");
        }

        // Team minima reserve scarce-side tickets before filling oldest leftovers.
        var crowded = new[] { Human("a0", 0, 0), Human("a1", 0, 1), Human("a2", 0, 2),
            Human("a3", 0, 3), Human("b0", 1, 10), Human("b1", 1, 11), Human("b2", 1, 12), Human("other", 2, -1) };
        var cohort = MagFactionMatchmaking.ForProfile(crowded, Profile(0, 1, maximum: 6, team: 3),
            3, 4, new[] { 1, 2 });
        Check(cohort != null && cohort.Players.Select(p => p.TicketId).SequenceEqual(new[] { "a0", "a1", "b0", "b1" }),
            "Fill must honor role minima before oldest global fill and preserve output order");
        var capped = MagFactionMatchmaking.ForProfile(crowded, Profile(0, 1, maximum: 6, team: 3),
            2, 64, new[] { 1, 1 });
        Check(capped.Players.Select(p => p.TicketId).SequenceEqual(new[] { "a0", "a1", "a2", "b0", "b1", "b2" }),
            "Profile global and team caps must bound cohort");
        Check(MagFactionMatchmaking.ForProfile(crowded, Profile(0, 1, maximum: 4, team: 2),
            5, 8, new[] { 1, 1 }) == null, "Insufficient profile capacity must not form match");

        // Asymmetric minima can permit only one orientation; role draw bound is one.
        var asymmetric = new[] { Human("old", 0, 0), Human("peer0", 1, 1), Human("peer1", 1, 2) };
        bounds.Clear();
        var oriented = MagFactionMatchmaking.Select(asymmetric, new[] { Profile(0, 1), Profile(1, 0) },
            3, 8, new[] { 2, 1 }, n => { bounds.Add(n); return 0; });
        Check(oriented != null && oriented.Profile.AttackingFaction == 1 &&
            bounds.SequenceEqual(new[] { 1, 1 }), "Infeasible orientation entered random draw");
        var single = new[] { Human("late", 1, 0) };
        Check(MagFactionMatchmaking.Select(single, Profiles(), 1, 64, new[] { 0, 0 }, n => 0) == null,
            "One human must not form a new match");
        Check(MagFactionMatchmaking.Select(new[] { Human("same-a", 0, 0), Human("same-b", 0, 1) },
            Profiles(), 1, 64, new[] { 0, 0 }, n => 0) == null, "Same-faction queue formed an opposing match");
        // Profiles the worker fills with bots may start from one human, in any mode,
        // as attacker or defender; the operator's configured minima still apply.
        var botFilled = Profiles().Select(p => p with { BotFillTotal = 64 }).ToArray();
        foreach (int mode in new[] { 0, 1, 2 })
        foreach (byte faction in new byte[] { 0, 1, 2 })
        {
            var solo = MagFactionMatchmaking.Select(new[] { Human("solo", faction, 0, mode) }, botFilled, 1, 64, new[] { 0, 0 }, n => 0);
            Check(solo != null && solo.Profile.GameType == mode && solo.Profile.BotFill &&
                (solo.Profile.AttackingFaction == faction || solo.Profile.DefendingFaction == faction) &&
                solo.Players.Single().TicketId == "solo", "One human did not form a bot-filled match");
        }
        Check(MagFactionMatchmaking.Select(single, botFilled, 2, 64, new[] { 0, 0 }, n => 0) == null,
            "A configured two-human minimum was ignored for a bot-filled profile");
        Check(MagFactionMatchmaking.Select(single, botFilled, 1, 64, new[] { 1, 1 }, n => 0) == null,
            "Configured per-side minima were ignored for a bot-filled profile");
        Check(MagFactionMatchmaking.Select(new[] { Human("solo", 1, 0, 2) }, Profiles().Concat(botFilled.Where(p => p.GameType == 2)
                .Select(p => p with { ProfileId = p.ProfileId + "-bots" })).ToArray(), 1, 64, new[] { 0, 0 }, n => 0)?.Profile.BotFill == true,
            "A one-human formation chose a profile without bot fill");
        Check(MagFactionMatchmaking.FormationMinimum(Profile(0, 1), 1) == 2 &&
            MagFactionMatchmaking.FormationMinima(Profile(0, 1), new[] { 0, 0 }).SequenceEqual(new[] { 1, 1 }),
            "Profiles without bot fill lost the two-human floor");
        var late = MagFactionMatchmaking.ForProfile(single, Profile(0, 1), 1, 64, new[] { 0, 0 });
        Check(late != null && late.Players.Single().TicketId == "late", "Fixed profile must allow one defender late join");
        Check(MagFactionMatchmaking.ForProfile(new[] { Human("late-attacker", 0, 0) }, Profile(0, 1),
            1, 64, new[] { 0, 0 }) != null, "Fixed profile must allow one attacker late join");
        Check(MagFactionMatchmaking.ForProfile(new[] { Human("wrong-side", 2, 0) }, Profile(0, 1),
            1, 64, new[] { 0, 0 }) == null, "Third faction admitted to fixed match");

        // Validate all inputs, even entries that would otherwise remain unselected.
        var pair = new[] { Human("a", 0, 0), Human("b", 1, 1) };
        Throws<ArgumentException>(() => MagFactionMatchmaking.Select(pair.Concat(new[] { Human("a", 2, 2) }).ToArray(),
            Profiles(), 2, 64, new[] { 1, 1 }, n => 0));
        foreach (var bad in new[] { Human("", 0, 0), Human("bad-faction", 3, 0), Human("bad-mode", 0, 0, 3) })
            Throws<ArgumentException>(() => MagFactionMatchmaking.Select(new[] { bad }, Profiles(), 2, 64, new[] { 1, 1 }, n => 0));
        foreach (var bad in new[] { Profile(0, 0), Profile(3, 1), Profile(0, 1, mode: 3),
            Profile(0, 1, maximum: 65), Profile(0, 1, team: 33), Profile(0, 1, team: 0),
            Profile(0, 1) with { BotFillTotal = 1 }, Profile(0, 1, maximum: 8) with { BotFillTotal = 9 },
            new MagMatchProfile(" ", 0, 0, 1, 64, 32) })
            Throws<ArgumentException>(() => MagFactionMatchmaking.Select(pair, new[] { bad }, 2, 64, new[] { 1, 1 }, n => 0));
        Throws<ArgumentException>(() => MagFactionMatchmaking.Select(pair, new[] { Profile(0, 1), Profile(0, 1) },
            2, 64, new[] { 1, 1 }, n => 0));
        foreach (var bad in new[] { new[] { 1 }, new[] { -1, 1 }, new[] { 33, 32 }, new[] { int.MaxValue, 1 } })
            Throws<ArgumentException>(() => MagFactionMatchmaking.Select(pair, Profiles(), 2, 64, bad, n => 0));
        Throws<ArgumentException>(() => MagFactionMatchmaking.Select(pair, Profiles(), 0, 64, new[] { 1, 1 }, n => 0));
        Throws<ArgumentException>(() => MagFactionMatchmaking.Select(pair, Profiles(), 3, 2, new[] { 1, 1 }, n => 0));
        Throws<ArgumentException>(() => MagFactionMatchmaking.Select(pair, Profiles(), 2, 65, new[] { 1, 1 }, n => 0));
        Throws<ArgumentNullException>(() => MagFactionMatchmaking.Select(null, Profiles(), 2, 64, new[] { 1, 1 }, n => 0));
        Throws<ArgumentNullException>(() => MagFactionMatchmaking.Select(pair, null, 2, 64, new[] { 1, 1 }, n => 0));
        Throws<ArgumentNullException>(() => MagFactionMatchmaking.Select(pair, Profiles(), 2, 64, new[] { 1, 1 }, null));
        Throws<ArgumentOutOfRangeException>(() => MagFactionMatchmaking.Select(pair, Profiles(), 2, 64, new[] { 1, 1 }, n => -1));
        Throws<ArgumentOutOfRangeException>(() => MagFactionMatchmaking.Select(pair, Profiles(), 2, 64, new[] { 1, 1 }, n => n));
        int randomCall = 0;
        Throws<ArgumentOutOfRangeException>(() => MagFactionMatchmaking.Select(pair, Profiles(), 2, 64, new[] { 1, 1 },
            n => randomCall++ == 0 ? 0 : n));
        QueuedOpponent();
    }

    // 2.12 local worlds: when the oldest human's faction may face more than one attacker, the opponent
    // is the faction with humans queued (more humans first, then the older queue), not a draw.
    static void QueuedOpponent()
    {
        // Bot-filled Sabotage on one S.V.E.R. map: Valor and Raven attack, nobody else.
        var sabotage = new[] { Profile(0, 2) with { BotFillTotal = 16 }, Profile(1, 2) with { BotFillTotal = 16 } };
        MagFactionSelection Pick(MagQueuedHuman[] queue, bool prefer, Func<int, int> draw) =>
            MagFactionMatchmaking.Select(queue, sabotage, 1, 64, new[] { 0, 0 }, draw, preferQueuedOpponent: prefer);
        byte Attacker(MagFactionSelection selection) => selection.Profile.AttackingFaction;

        // The random draw picks Valor (n => 0) or Raven (n => n - 1); only one of them is waiting.
        var sverThenRaven = new[] { Human("sver", 2, 0), Human("raven", 1, 1) };
        var bounds = new List<int>();
        var preferred = Pick(sverThenRaven, true, n => { bounds.Add(n); return 0; });
        Check(Attacker(preferred) == 1 && preferred.Players.Select(p => p.TicketId).SequenceEqual(new[] { "sver", "raven" }),
            "An oldest S.V.E.R. human was not matched against the queued Raven attacker");
        Check(bounds.SequenceEqual(new[] { 1 }), "The queued opponent still consumed an opponent draw");
        Check(Attacker(Pick(sverThenRaven, false, n => 0)) == 0, "Without the 2.12 preference the opponent is no longer drawn");
        Check(Attacker(Pick(new[] { Human("sver", 2, 0), Human("valor", 0, 1) }, true, n => n - 1)) == 0,
            "An oldest S.V.E.R. human was not matched against the queued Valor attacker");

        // More queued humans win; on a tie the older queue does.
        Check(Attacker(Pick(new[] { Human("sver", 2, 0), Human("valor", 0, 1), Human("raven-a", 1, 2), Human("raven-b", 1, 3) }, true, n => 0)) == 1,
            "The larger attacker queue lost to an older single human");
        Check(Attacker(Pick(new[] { Human("sver", 2, 0), Human("raven", 1, 1), Human("valor", 0, 2) }, true, n => 0)) == 1,
            "On equal queues the older attacker queue lost");
        Check(Attacker(Pick(new[] { Human("sver", 2, 0), Human("valor", 0, 1), Human("raven", 1, 2) }, true, n => n - 1)) == 0,
            "On equal queues the older attacker queue lost");
        // Humans queued for another mode do not count.
        Check(Attacker(Pick(new[] { Human("sver", 2, 0), Human("raven-other-mode", 1, 1, 1) }, true, n => 0)) == 0,
            "A human queued for another mode chose the opponent");

        // Nobody else waiting: the opponent is still drawn.
        foreach (int draw in new[] { 0, 1 })
        {
            bounds.Clear();
            var alone = Pick(new[] { Human("sver", 2, 0) }, true, n => { bounds.Add(n); return n == 2 ? draw : 0; });
            Check(Attacker(alone) == (draw == 0 ? 0 : 1) && bounds.SequenceEqual(new[] { 2, 1 }), "A lone S.V.E.R. human lost the opponent draw");
        }
        // An oldest attacker keeps its own row; the defender queue does not change it.
        Check(Attacker(Pick(new[] { Human("raven", 1, 0), Human("valor", 0, 1), Human("sver", 2, 2) }, true, n => 0)) == 1,
            "The oldest attacker did not select its own row");

        // A full matrix world: the opponent with humans queued is chosen, the orientation still drawn.
        var full = MagFactionMatchmaking.Select(new[] { Human("valor", 0, 0), Human("sver", 2, 1) }, Profiles(), 1, 64, new[] { 0, 0 },
            n => 0, preferQueuedOpponent: true);
        Check(full != null && full.Profile.Serves(2) && full.Profile.Serves(0), "A full-matrix world ignored the queued opponent");
    }
}
