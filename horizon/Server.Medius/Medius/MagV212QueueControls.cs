using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using RT.Models.MAG;

namespace Server.Medius
{
    /// <summary>
    /// Tells 2.12 clients which Deploy queues are open (0x01FE). The client shows a padlock on a closed mode, and
    /// reads the enable flags only from this message: it discards the ones in the status reply 0x0264.
    /// </summary>
    /// <remarks>
    /// <para><b>What closes a queue.</b> A mode with no configured world is closed for everyone, and a mode whose
    /// match profiles leave a faction out is closed for that faction. A world that is down stays open: the join is
    /// then refused as "queue disabled", which is better than a padlock on a mode that is back in seconds.</para>
    /// <para><b>When it is sent.</b> With every accepted MLS sign-in, because the client keeps the flags until the
    /// next message or a restart and may carry another server's. Once more with the first status reply at least
    /// <see cref="RepeatAfter"/> later: a client that has not yet registered its handler drops the message
    /// silently. After that only when the flags really changed, held for <see cref="SettleTime"/>, and only beside
    /// a status reply the client asked for. In a running server they change only when an extra world starts late
    /// and turns out not to serve every faction.</para>
    /// <para><b>The header.</b> The 16 key words and the transaction are 0. The client stores both and reads
    /// neither for this message, which answers no request.</para>
    /// <para><see cref="Variable"/> = <c>0</c> sends nothing. <see cref="LabVariable"/> is a lab lever.</para>
    /// </remarks>
    public sealed class MagV212QueueControls
    {
        public const string Variable = "MAG_V212_QUEUE_CONTROLS";
        /// <summary>Lab only: replaces the flags of the named modes, e.g. <c>suppression=111,interdiction=101</c>
        /// (Valor, Raven, S.V.E.R.). It changes what the client shows, never what the server serves.</summary>
        public const string LabVariable = "MAG_V212_LAB_QUEUE_FLAGS";

        public static readonly TimeSpan RepeatAfter = TimeSpan.FromSeconds(5);
        public static readonly TimeSpan SampleInterval = TimeSpan.FromSeconds(5);
        public static readonly TimeSpan SettleTime = TimeSpan.FromSeconds(60);
        static readonly string[] Factions = { "Valor", "Raven", "S.V.E.R." };
        static readonly (int Value212, string EngineName, string Mode, int LegacyGameType, bool Confirmed)[] Types =
            Mag212LobbyTranslation.GameTypes.Where(type => type.Value212 < Mag212LobbyTranslation.ArrayGameTypes).ToArray();

        /// <summary>What one MLS session was last sent.</summary>
        public sealed class SessionState
        {
            internal DateTime? SentAt;
            internal uint Sent;
            internal bool Repeated;
        }

        readonly Func<IMagGameplayLobby> _lobby;
        readonly IReadOnlyDictionary<int, uint> _lab;
        readonly object _gate = new();
        uint _settled, _candidate;
        DateTime _candidateSince;
        DateTime? _nextSample;

        public MagV212QueueControls(Func<IMagGameplayLobby> lobby, IReadOnlyDictionary<int, uint> lab = null)
        {
            _lobby = lobby ?? throw new ArgumentNullException(nameof(lobby));
            _lab = lab ?? new Dictionary<int, uint>();
        }

        /// <summary>Null when switched off, or when this is not a server with local 2.12 worlds. Invalid settings,
        /// or the lab lever where nothing would be sent, throw.</summary>
        public static MagV212QueueControls FromEnvironment(Func<string, string> environment, bool localV212, Func<IMagGameplayLobby> lobby)
        {
            bool on = MagV212Switch.OnUnlessZero(Variable, environment) && localV212;
            var lab = ParseLab(environment(LabVariable));
            if (lab.Count != 0 && !on)
                throw new InvalidDataException($"{LabVariable} requires a server with local 2.12 worlds and {Variable} not 0.");
            return on ? new MagV212QueueControls(lobby, lab) : null;
        }

        /// <summary>Parses <c>mode=VRS</c> entries (three 0/1 digits: Valor, Raven, S.V.E.R.) separated by commas,
        /// by 2.12 game type. Empty when unset.</summary>
        public static IReadOnlyDictionary<int, uint> ParseLab(string value)
        {
            var flags = new Dictionary<int, uint>();
            foreach (string entry in (value ?? "").Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
            {
                var parts = entry.Split('=', StringSplitOptions.TrimEntries);
                int type = parts.Length == 2 ? Array.FindIndex(Types, t => t.Mode.Equals(parts[0], StringComparison.OrdinalIgnoreCase)) : -1;
                if (type < 0 || parts[1].Length != 3 || parts[1].Any(c => c is not ('0' or '1')) ||
                    !flags.TryAdd(type, (uint)Enumerable.Range(0, 3).Sum(faction => parts[1][faction] == '1' ? 1 << faction : 0)))
                    throw new InvalidDataException($"{LabVariable} entry \"{entry}\" is not mode=VRS, each mode once: a mode of " +
                        $"{string.Join(", ", Types.Select(t => t.Mode.ToLowerInvariant()))} and three 0/1 digits for Valor, Raven and S.V.E.R.");
            }
            return flags;
        }

        /// <summary>The open queues now, bit 2.12 type * 3 + faction.</summary>
        public static uint Open(IMagGameplayLobby lobby, IReadOnlyDictionary<int, uint> lab)
        {
            uint open = 0;
            for (int type = 0; type < Types.Length; type++)
            {
                uint factions = 0;
                if (!lab.TryGetValue(type, out factions))
                    for (byte faction = 0; faction < 3; faction++)
                        if (lobby.Offer(Types[type].LegacyGameType, faction).Availability is MagModeAvailability.Open or MagModeAvailability.Unavailable)
                            factions |= 1u << faction;
                open |= factions << (type * 3);
            }
            return open;
        }

        /// <summary>The message for a set of open queues: every row, always, since it replaces all the client holds.
        /// No level limit, the clan flag set, and the last three bits as the client itself starts (Clan Deploy
        /// available, an unknown flag set, another clear).</summary>
        public static MagQueueControls212 Message(uint open)
        {
            var message = new MagQueueControls212 { ControlFlags = new[] { true, true, false } };
            for (int type = 0; type < Mag212LobbyTranslation.ArrayGameTypes; type++)
                message.Rows[type] = new MagQueueControl212 { Value = 0,
                    Flags = new[] { true, Bit(type, 0), Bit(type, 1), Bit(type, 2) } };
            return message;
            bool Bit(int type, int faction) => (open >> (type * 3 + faction) & 1) != 0;
        }

        /// <summary>The closed queues in words, for the log.</summary>
        public static string Closed(uint open)
        {
            var closed = Types.Select((type, index) => (type.Mode, Row: ~(open >> (index * 3)) & 7)).Where(row => row.Row != 0)
                .Select(row => row.Mode + (row.Row == 7 ? "" : $"({string.Join("/", Factions.Where((_, faction) => (row.Row >> faction & 1) != 0))})")).ToArray();
            return closed.Length == 0 ? "none" : string.Join(", ", closed);
        }

        /// <summary>The flags to show: the first sample, then a new one only after it held for <see cref="SettleTime"/>.</summary>
        uint Settled(DateTime now)
        {
            lock (_gate)
            {
                if (now < _nextSample) return _settled;
                uint open = Open(_lobby(), _lab);
                if (_nextSample == null) _settled = _candidate = open;
                else if (open != _candidate) { _candidate = open; _candidateSince = now; }
                else if (open != _settled && now - _candidateSince >= SettleTime) _settled = open;
                _nextSample = now + SampleInterval;
                return _settled;
            }
        }

        /// <summary>The message for an accepted sign-in. Never null.</summary>
        public MagQueueControls212 SignedIn(SessionState session, DateTime now, out uint open)
        {
            open = session.Sent = Settled(now);
            session.SentAt = now; session.Repeated = false;
            return Message(open);
        }

        /// <summary>The message to send before a status reply, or null when the session needs none.</summary>
        public MagQueueControls212 StatusRequested(SessionState session, DateTime now, out uint open)
        {
            open = session.Sent;
            if (session.SentAt is not DateTime sent) return null;
            open = Settled(now);
            bool repeat = !session.Repeated && now - sent >= RepeatAfter;
            if (!repeat && open == session.Sent) return null;
            session.Repeated |= repeat; session.Sent = open;
            return Message(open);
        }
    }
}
