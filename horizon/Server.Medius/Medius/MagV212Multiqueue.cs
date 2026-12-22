using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using RT.Models.MAG;

namespace Server.Medius
{
    /// <summary>
    /// 2.12's Multiqueue: a join by mode (kind 1) whose mask names several modes. One of them is chosen here, and
    /// the lobby then handles an ordinary join for that mode.
    /// </summary>
    /// <remarks>
    /// <para>A mode is eligible when its world is up, serves the player's faction, and the player owns its pack as
    /// far as the client's Unlocks says (the DLC join guard's own rule, open when unreadable or switched off).</para>
    /// <para>Of those, a mode where the player meets other humans comes first (a running match with a seat, or
    /// humans waiting), then one that starts at once, then the rest; more humans win, and equal modes are drawn at
    /// random. A mode whose running match has no seat counts as "the rest".</para>
    /// <para>The player waits in the chosen mode only. Cancel names no mode, so it ends that wait as usual, and
    /// the join answer names none either. <see cref="Variable"/> = <c>0</c> turns the choice off: such a mask is
    /// then refused as a mode no world serves.</para>
    /// </remarks>
    public static class MagV212Multiqueue
    {
        public const string Variable = "MAG_V212_MULTIQUEUE";

        /// <summary>One requested mode. <paramref name="GameType"/> is the lobby's, or -1 when it has none.</summary>
        public sealed record Mode(string Name, int GameType, MagModeOffer Offer, bool Owned)
        {
            public bool Eligible => Offer.Availability == MagModeAvailability.Open && Owned;
            /// <summary>What a player asking for this mode alone would be told.</summary>
            public MagJoinResult212 Refusal => Offer.Availability switch
            {
                MagModeAvailability.Open => Owned ? MagJoinResult212.Joined : MagJoinResult212.ContentRequired,
                MagModeAvailability.FactionNotServed => MagJoinResult212.FactionNotSupported,
                _ => MagJoinResult212.QueueDisabled
            };
            internal int Rank => Offer.Humans > 0 ? Offer.StartsNow ? 3 : 2 : Offer.StartsNow ? 1 : 0;
            public override string ToString() => Eligible ? $"{Name}(humans={Offer.Humans},starts_now={(Offer.StartsNow ? 1 : 0)})" : $"{Name}({Refusal})";
        }

        /// <summary>The chosen mode, or null with the refusal to send.</summary>
        public sealed record Choice(Mode Chosen, MagJoinResult212 Refusal, IReadOnlyList<Mode> Requested)
        {
            public MagRetailJoinGameRequest Join { get; init; }
            /// <summary>One line: the mask's modes with why each was eligible or not. No account or character.</summary>
            public string LogLine => $"MAG 2.12 Multiqueue {(Chosen == null ? $"refused: result={(byte)Refusal}" : $"chose {Chosen.Name}")} from {string.Join(" ", Requested)}";
        }

        public static bool Applies(bool enabled, MagJoinGame212Request request) =>
            enabled && request.Kind == 1 && BitOperations.PopCount(request.Value0) > 1;

        /// <summary>The requested modes in mask order. Bits past the client's game types are not modes.</summary>
        public static IReadOnlyList<Mode> Requested(uint mask, Func<int, MagModeOffer> offer, Func<int, bool> owned) =>
            Mag212LobbyTranslation.GameTypes.Where(type => (mask >> type.Value212 & 1) != 0).Select(type => new Mode(type.Mode, type.LegacyGameType,
                type.LegacyGameType < 0 ? new MagModeOffer(MagModeAvailability.NotServed) : offer(type.LegacyGameType),
                type.LegacyGameType < 0 || owned(type.LegacyGameType))).ToArray();

        /// <summary>Chooses among the requested modes. With none eligible the refusal is the one the player can act
        /// on: a missing pack, then an unserved faction, then a disabled queue.</summary>
        /// <param name="nextRandom">A uniform draw from 0 to its argument, exclusive.</param>
        public static Choice Choose(IReadOnlyList<Mode> requested, Func<int, int> nextRandom)
        {
            var eligible = requested.Where(mode => mode.Eligible).ToArray();
            if (eligible.Length == 0)
            {
                var refusals = requested.Select(mode => mode.Refusal).ToHashSet();
                return new Choice(null, refusals.Contains(MagJoinResult212.ContentRequired) ? MagJoinResult212.ContentRequired :
                    refusals.Contains(MagJoinResult212.FactionNotSupported) ? MagJoinResult212.FactionNotSupported : MagJoinResult212.QueueDisabled, requested);
            }
            var best = eligible.GroupBy(mode => (mode.Rank, mode.Offer.Humans)).OrderByDescending(group => group.Key).First().ToArray();
            return new Choice(best[best.Length == 1 ? 0 : nextRandom(best.Length)], MagJoinResult212.Joined, requested);
        }

        /// <summary>Resolves a session's Multiqueue join against the lobby. The result carries an ordinary join for
        /// the chosen mode, with the request's transaction, or no join and the refusal.</summary>
        public static Choice Resolve(IMagGameplayLobby lobby, MagMlsSession session, bool dlcGuard, MagJoinGame212Request request, Func<int, int> nextRandom)
        {
            // Without a readable character no world could place the join.
            if (lobby.SavedFaction(session) is not byte faction) return new Choice(null, MagJoinResult212.Failed, Array.Empty<Mode>());
            var choice = Choose(Requested(request.Value0, gameType => lobby.Offer(gameType, faction),
                gameType => !MagV212DlcJoinGuard.Evaluate(dlcGuard, session, new MagRetailJoinGameRequest { Preference = 1, Value = (uint)gameType }).Refuse), nextRandom);
            if (choice.Chosen == null) return choice;
            var join = Mag212LobbyTranslation.ToLobby(request);
            join.Value = (uint)choice.Chosen.GameType;
            return choice with { Join = join };
        }

        /// <summary>The refusal, in the lobby's join response class; the 2.12 translation writes it as 0x0013.</summary>
        public static MagJoinGameResponse Refusal(int transactionId, MagJoinResult212 result) =>
            new MagRetailJoinGameResponse { TransactionId = transactionId, Result = 2, Result212 = result };
    }
}
