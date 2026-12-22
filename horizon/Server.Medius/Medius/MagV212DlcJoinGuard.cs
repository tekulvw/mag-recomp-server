using System;
using System.IO;
using System.Linq;
using RT.Models.MAG;

namespace Server.Medius
{
    /// <summary>
    /// Refuses a 2.12 join for an add-on mode (Escalation, Interdiction) when the client's own Unlocks message
    /// (0x0257) left that pack out of its owned products. Without the pack the client is admitted, cannot load the
    /// level and drops with "Unknown network error"; refused, it is told that the mode needs
    /// downloadable content.
    /// </summary>
    /// <remarks>
    /// <para>The owned list holds indices into the client's product table: 0 power_pack_1 (Interdiction),
    /// 1 power_pack_2 (Escalation), 2 gear_pack_1, 3 demo_mag_unlock, 4 mag_unlock. Clients that claim every
    /// add-on always list 0..4; clients that read the pack's licence leave out a missing pack.</para>
    /// <para>The guard fails open: a session with no readable 0x0257 joins as before, and that is logged. So does
    /// one whose owned list is empty: the client sends that when its product table is not loaded, and one that
    /// did load it lists at least gear_pack_1, which the base update installs. The guard
    /// applies only to protocol 1793 joins by mode (kind 1); a 1740 session never reaches it.
    /// <see cref="Variable"/> = <c>0</c> turns it off.</para>
    /// </remarks>
    public static class MagV212DlcJoinGuard
    {
        public const string Variable = "MAG_V212_DLC_JOIN_GUARD";
        /// <summary>The join result that tells the player the mode needs downloadable content.</summary>
        public const MagJoinResult212 NotEntitledResult = MagJoinResult212.ContentRequired;
        /// <summary>Product indices of the two add-on packs in 0x0257's owned list.</summary>
        public const int InterdictionProduct = 0, EscalationProduct = 1;

        /// <summary>Unset, empty or <c>1</c>: on. <c>0</c>: off. Anything else is refused at startup.</summary>
        public static bool EnabledFromEnvironment(Func<string, string> environment)
        {
            string value = environment(Variable)?.Trim();
            if (string.IsNullOrEmpty(value) || value == "1") return true;
            if (value == "0") return false;
            throw new InvalidDataException($"{Variable} must be 0 or 1 (unset means 1).");
        }

        public enum Outcome
        {
            /// <summary>Not a 2.12 join by mode for an add-on mode, or the guard is off.</summary>
            NotGuarded,
            /// <summary>The session's 0x0257 lists the mode's pack.</summary>
            Owned,
            /// <summary>No 0x0257 reached the session: admitted (fail open).</summary>
            AllowedNoUnlocks,
            /// <summary>The session's 0x0257 could not be read: admitted (fail open).</summary>
            AllowedUnreadableUnlocks,
            /// <summary>The session's 0x0257 names no owned product at all: admitted (fail open).</summary>
            AllowedEmptyUnlocks,
            /// <summary>The session's 0x0257 leaves the mode's pack out: refused with join result 8 (content required).</summary>
            Refused
        }

        public readonly record struct Verdict(Outcome Outcome, string Mode, int Product)
        {
            public bool Refuse => Outcome == Outcome.Refused;
        }

        /// <summary>The add-on mode a lobby game type names, with its pack's product index.</summary>
        public static bool TryAddOnMode(uint lobbyGameType, out string mode, out int product)
        {
            (mode, product) = lobbyGameType switch
            {
                (uint)MagMatchProfile.EscalationGameType => ("Escalation", EscalationProduct),
                (uint)MagMatchProfile.InterdictionGameType => ("Interdiction", InterdictionProduct),
                _ => (null, -1)
            };
            return mode != null;
        }

        /// <summary>Decides a join after the 2.12 translation (<see cref="Mag212LobbyTranslation.ToLobby"/>).</summary>
        public static Verdict Evaluate(bool enabled, uint protocolVersion, MagJoinGameRequest join,
            MagMlsSession.Unlocks212State unlocks, System.Collections.Generic.IReadOnlySet<int> owned)
        {
            if (!enabled || protocolVersion != 1793 || join is not MagRetailJoinGameRequest { Preference: 1 } ||
                !TryAddOnMode(join.Value, out string mode, out int product))
                return new Verdict(Outcome.NotGuarded, null, -1);
            if (unlocks == MagMlsSession.Unlocks212State.None || (unlocks == MagMlsSession.Unlocks212State.Read && owned == null))
                return new Verdict(Outcome.AllowedNoUnlocks, mode, product);
            if (unlocks == MagMlsSession.Unlocks212State.Unreadable)
                return new Verdict(Outcome.AllowedUnreadableUnlocks, mode, product);
            if (owned.Count == 0) return new Verdict(Outcome.AllowedEmptyUnlocks, mode, product);
            return new Verdict(owned.Contains(product) ? Outcome.Owned : Outcome.Refused, mode, product);
        }

        public static Verdict Evaluate(bool enabled, MagMlsSession session, MagJoinGameRequest join) =>
            Evaluate(enabled, session.WireProtocolVersion, join, session.Unlocks212, session.OwnedProducts212);

        /// <summary>The one log line for a guarded join, or null when nothing is worth a line. It names the mode,
        /// the reason and the indices the client called owned; never an account or console identity.</summary>
        public static string LogLine(Verdict verdict, System.Collections.Generic.IReadOnlySet<int> owned) => verdict.Outcome switch
        {
            Outcome.Refused => $"MAG 2.12 DLC join refused: mode={verdict.Mode} reason=pack-not-owned product={verdict.Product} " +
                $"owned={string.Join(",", owned.OrderBy(value => value))} result={(byte)NotEntitledResult}",
            Outcome.AllowedNoUnlocks => $"MAG 2.12 DLC join allowed: mode={verdict.Mode} reason=no-unlocks-received (fail open)",
            Outcome.AllowedUnreadableUnlocks => $"MAG 2.12 DLC join allowed: mode={verdict.Mode} reason=unlocks-unreadable (fail open)",
            Outcome.AllowedEmptyUnlocks => $"MAG 2.12 DLC join allowed: mode={verdict.Mode} reason=owned-list-empty (fail open)",
            _ => null
        };

        /// <summary>The refusal, in the lobby's join response class; the 2.12 translation writes it as 0x0013.</summary>
        public static MagJoinGameResponse Refusal(int transactionId) =>
            new MagRetailJoinGameResponse { TransactionId = transactionId, Result = 2, Result212 = NotEntitledResult };
    }
}
