using System;
using System.IO;
using System.Linq;
using RT.Models.MAG;

namespace Server.Medius
{
    /// <summary>Whether a local world would take a faction's join for a mode.</summary>
    public enum MagModeAvailability
    {
        /// <summary>No world is configured for the mode.</summary>
        NotServed,
        /// <summary>The mode's world has no match profile for the faction (or does not admit it).</summary>
        FactionNotServed,
        /// <summary>The mode's world is configured and down, or has not started yet.</summary>
        Unavailable,
        /// <summary>A join would be queued or admitted.</summary>
        Open
    }

    /// <summary>What a local world offers one faction for one mode.</summary>
    /// <param name="Humans">Humans the player would meet: those waiting for the mode, and those in its running
    /// match while it has a seat for the faction. 0 when a running match has no seat, since the player would
    /// wait for the match after it.</param>
    /// <param name="StartsNow">Whether the join would enter or form a match at once, rather than wait for
    /// more humans or for a running match to end.</param>
    public readonly record struct MagModeOffer(MagModeAvailability Availability, int Humans = 0, bool StartsNow = false);

    public sealed partial class LocalDmeHost
    {
        /// <summary>This world's offer for a lobby game type and faction. The match profiles are kept while the
        /// worker is down, so an unserved faction stays <see cref="MagModeAvailability.FactionNotServed"/>.</summary>
        public MagModeOffer Offer(int gameType, byte faction)
        {
            lock (_gate)
            {
                if (UsesFactionMatchmaking ? !_matchProfiles.Any(p => p.GameType == gameType) : gameType != _gameType)
                    return new MagModeOffer(MagModeAvailability.NotServed);
                var profiles = _matchProfiles.Where(p => p.GameType == gameType && p.Serves(faction)).ToArray();
                if (UsesFactionMatchmaking ? profiles.Length == 0 : !_allowedFactions.Contains(faction))
                    return new MagModeOffer(MagModeAvailability.FactionNotServed);
                if (!ReadyForAdmission) return new MagModeOffer(MagModeAvailability.Unavailable);

                PurgeHumanQueue();
                var waiting = _humanQueue.Snapshot().Select(entry => entry.Human).Where(human => human.GameType == gameType).ToList();
                int maximum = Math.Min(_maximumPlayers, _portBudget.Available);
                var live = _reservations.Values.Where(r => IsLiveCohort(r) && r.TerminalMatchId == null).ToArray();
                if (live.Length != 0)
                {
                    // The pump's late-admission rule: the running match's own profile, with a seat on the faction's side.
                    bool seat = _portBudget.Available > 0 && (UsesFactionMatchmaking
                        ? _formedProfile is { } formed && formed.GameType == gameType && formed.Serves(faction) &&
                          live.Length < Math.Min(_maximumPlayers, formed.HumanCapacity) && live.Count(r => r.Faction == faction) < formed.HumanTeamCapacity
                        : live.Length < _maximumPlayers);
                    return seat ? new MagModeOffer(MagModeAvailability.Open, live.Length + waiting.Sum(human => human.Size), true)
                        : new MagModeOffer(MagModeAvailability.Open);
                }
                int humans = waiting.Sum(human => human.Size);
                waiting.Add(new MagQueuedHuman("offer", gameType, faction, long.MaxValue));
                bool starts = !UsesFactionMatchmaking || profiles.Any(profile => maximum >= StartupFor(profile).MinimumPlayers &&
                    MagFactionMatchmaking.ForProfile(waiting, profile, StartupFor(profile).MinimumPlayers, maximum, MinimaFor(profile)) != null);
                return new MagModeOffer(MagModeAvailability.Open, humans, starts);
            }
        }

        /// <summary>The faction of a session's selected character, or null when it cannot be read.</summary>
        public byte? SavedFaction(MagMlsSession session)
        {
            if (session?.AuthenticatedAccount == null) return null;
            try
            {
                byte? faction = _store.ReadForAccount(session.AuthenticatedAccount).SingleOrDefault(c => c.Id == session.CharacterId)?.Faction;
                return faction <= 2 ? faction : null;
            }
            catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException) { return null; }
        }
    }
}
