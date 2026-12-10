using System;
using System.Collections.Generic;
using System.Linq;

namespace Server.Medius
{
    /// <summary>
    /// The one reading of <c>MagAllowedFactions</c> (wire faction numbers: 0 Valor, 1 Raven, 2 S.V.E.R.).
    /// Matchmaking, the MAPS hello faction mask and character creation all derive from it so they
    /// cannot disagree. Null means every faction, as before the setting existed.
    /// </summary>
    public static class MagFactionAvailability
    {
        /// <summary>Every faction: the hello mask the client has always been sent.</summary>
        public const uint AllFactionsMask = 0b111;

        /// <summary>The configured factions, or all three when unset. Rejects empty, duplicate or out-of-range values.</summary>
        public static int[] Normalize(IReadOnlyCollection<int> allowedFactions)
        {
            var factions = allowedFactions == null ? new[] { 0, 1, 2 } : allowedFactions.ToArray();
            if (factions.Length == 0 || factions.Any(faction => faction < 0 || faction > 2) || factions.Distinct().Count() != factions.Length)
                throw new ArgumentException("Allowed factions must contain distinct values in 0..2.", nameof(allowedFactions));
            return factions;
        }

        /// <summary>The MAPS hello faction mask: bit f set for each allowed wire faction f (7 when unset).
        /// The client offers a faction at character creation only when its bit is set.</summary>
        public static uint Mask(IReadOnlyCollection<int> allowedFactions) =>
            Normalize(allowedFactions).Aggregate(0u, (mask, faction) => mask | 1u << faction);

        /// <summary>Whether a character of this wire faction may be created or matched.</summary>
        public static bool Allows(IReadOnlyCollection<int> allowedFactions, byte faction) =>
            faction <= 2 && (Mask(allowedFactions) & 1u << faction) != 0;
    }
}
