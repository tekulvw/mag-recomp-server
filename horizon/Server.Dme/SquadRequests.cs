using System;
using System.Buffers.Binary;
using System.Collections.Generic;
using System.Linq;
using RT.Common;
using RT.Models;

namespace Server.Dme
{
    // Squad requests: "Request Backup", "Request Medic" and the like
    // (docs/superpowers/specs/2026-11-25-voice-relay-design.md, "Squad requests"). A client sends one as
    // a group-addressed send to its squad's relay group, the transport and group voice uses too, so the
    // two are told apart by the message number inside. A squad request is a game message inside a
    // wrapper (SquadRequestMessage). LocalDmeHost.Voice relays them.

    /// <summary>Any group-addressed send (transport message 53 or 54), read as far as its content's
    /// message number: the address block described at <see cref="VoiceGroupSend"/>, then the application
    /// data, which opens with a two-byte big-endian message number. The number <see cref="Wrapped"/> is a
    /// wrapped game message: two bytes of inner length and two of target group follow, both big-endian, then
    /// the game message, which opens with its own number.</summary>
    /// <param name="Group">The one group addressed, or -1 when the send names none or several.</param>
    /// <param name="Message">The message number, or -1 when there are fewer than two bytes of data.</param>
    /// <param name="Inner">The number of the game message inside the wrapper, whether or not the wrapper's
    /// length and group are right, or -1 without a wrapper or when the data ends before it.</param>
    public readonly record struct GroupSend(int Group, int AppOffset, int Message, int AppLength, int Inner = -1)
    {
        /// <summary>Message class 2 (game message), type 0.</summary>
        public const ushort Wrapped = 0x0200;
        /// <summary>The wrapper's class, type, inner length and target group.</summary>
        public const int WrapperLength = 6;

        /// <summary>False when the address block itself cannot be read.</summary>
        public static bool TryParse(ReadOnlySpan<byte> body, out GroupSend send)
        {
            send = default;
            if (body.Length < 1) return false;
            int maskBytes = body[0] & 0x7F, position = 1, baseGroup = 0;
            if ((body[0] & 0x80) != 0)
            {
                if (body.Length < 3) return false;
                baseGroup = body[1] | (body[2] << 8);
                position = 3;
            }
            if (maskBytes == 0 || body.Length < position + maskBytes) return false;
            int group = -1, groups = 0;
            for (int i = 0; i < maskBytes; i++)
                for (int bit = 0; bit < 8; bit++)
                    if ((body[position + i] & (1 << bit)) != 0) { group = baseGroup + 8 * i + bit; groups++; }
            position += maskBytes;
            var app = body.Slice(position);
            int message = app.Length < 2 ? -1 : BinaryPrimitives.ReadUInt16BigEndian(app);
            int inner = message != Wrapped || app.Length < WrapperLength + 2 ? -1 : BinaryPrimitives.ReadUInt16BigEndian(app.Slice(WrapperLength));
            send = new GroupSend(groups == 1 ? group : -1, position, message, app.Length, inner);
            return true;
        }

        /// <summary>Whether the DME hands a client message to the gameplay sink's Voice. While voice
        /// relaying is on, every group send; with it off, every one but voice while squad requests are on.
        /// Everything else keeps the default path.</summary>
        public static bool IsHandled(byte rtType, byte[] body) => VoiceGroupSend.IsTransport(rtType) &&
            (VoiceRelayOptions.Current.Enabled ||
             (SquadRequestOptions.Current.Enabled && !(TryParse(body, out var send) && send.Message == VoiceGroupSend.VoiceType)));
    }

    /// <summary>MAG_SQUAD_REQUESTS=0 turns squad request relaying off. It is on by default and does not
    /// need MAG_VOICE_RELAY; it needs the worker's voice_routing, the only source of squads here.</summary>
    public sealed class SquadRequestOptions
    {
        public const string Variable = "MAG_SQUAD_REQUESTS";
        public static readonly SquadRequestOptions Off = new SquadRequestOptions(false);
        public static SquadRequestOptions Current { get; set; } = FromEnvironment(Environment.GetEnvironmentVariable);

        public bool Enabled { get; }
        public SquadRequestOptions(bool enabled) { Enabled = enabled; }

        /// <summary>Unset, empty and 1 are on, 0 is off; anything else fails clearly.</summary>
        public static SquadRequestOptions FromEnvironment(Func<string, string> environment) =>
            environment?.Invoke(Variable) switch
            {
                null or "" or "1" => new SquadRequestOptions(true),
                "0" => Off,
                _ => throw new ArgumentException($"{Variable} must be 0 or 1."),
            };
    }

    /// <summary>The squad request message, big-endian throughout: the wrapper (<see cref="GroupSend"/>) with
    /// the inner length and the target group, then the message number, the sender's character index and the
    /// request. A character index is the DME client index.</summary>
    public readonly record struct SquadRequestMessage(int Group, ushort Character, byte Request)
    {
        public const ushort Type = 0x05DE;
        public const int InnerLength = 5, Length = GroupSend.WrapperLength + InnerLength;
        /// <summary>The client sends this one itself when a squad leader sets a waypoint.</summary>
        public const byte Waypoint = 5;
        /// <summary>The requests the game knows, by value.</summary>
        static readonly string[] Names = { "backup", "medic", "pickup", "repair", "revive", "waypoint" };

        public bool Known => Request < Names.Length;
        public static string Name(int request) => request >= 0 && request < Names.Length ? $"{request}({Names[request]})" : request.ToString();

        public static bool TryParse(ReadOnlySpan<byte> app, out SquadRequestMessage message)
        {
            message = default;
            if (app.Length != Length || BinaryPrimitives.ReadUInt16BigEndian(app) != GroupSend.Wrapped ||
                BinaryPrimitives.ReadUInt16BigEndian(app.Slice(2)) != InnerLength) return false;
            var inner = app.Slice(GroupSend.WrapperLength);
            if (BinaryPrimitives.ReadUInt16BigEndian(inner) != Type) return false;
            message = new SquadRequestMessage(BinaryPrimitives.ReadUInt16BigEndian(app.Slice(4)), BinaryPrimitives.ReadUInt16BigEndian(inner.Slice(2)), inner[4]);
            return true;
        }

        /// <summary>What a receiver gets: the message unchanged, wrapper included, behind the sender's DME
        /// client index, the form of all peer traffic (<see cref="VoiceListenerMessage"/>). A client drops a
        /// message without the wrapper.</summary>
        public static BaseScertMessage Build(int sender, byte[] body, GroupSend send) => VoiceListenerMessage.Build(sender, body, send.AppOffset);
    }

    /// <summary>A token bucket per key: <c>burst</c> at once, then one more every refill interval. Not
    /// thread-safe; the caller holds its world's lock.</summary>
    public sealed class RateAllowance
    {
        readonly int _burst, _refillMs;
        readonly Dictionary<int, (double tokens, long atMs)> _keys = new Dictionary<int, (double, long)>();

        public RateAllowance(int burst, int refillMs)
        {
            if (burst <= 0) throw new ArgumentOutOfRangeException(nameof(burst));
            if (refillMs <= 0) throw new ArgumentOutOfRangeException(nameof(refillMs));
            _burst = burst; _refillMs = refillMs;
        }

        public bool TryTake(int key, long nowMs)
        {
            double tokens = _burst;
            if (_keys.TryGetValue(key, out var state))
                tokens = Math.Min(_burst, state.tokens + Math.Max(0, nowMs - state.atMs) / (double)_refillMs);
            bool allowed = tokens >= 1;
            _keys[key] = (allowed ? tokens - 1 : tokens, nowMs);
            return allowed;
        }

        public void Forget(int key) => _keys.Remove(key);
    }

    public enum SquadRequestDrop { None, NotInMatch, NoSquadTable, BadSize, NotOwnSquad, GroupMismatch, NotSender, UnknownRequest, RateLimited }

    public sealed class SquadRequestDecision
    {
        public SquadRequestDrop Drop { get; private init; }
        /// <summary>The sender's squad index, or -1 when it has none or was not looked up.</summary>
        public int Squad { get; private init; } = -1;
        /// <summary>The request value, or -1 when the message did not parse.</summary>
        public int Request { get; private init; } = -1;
        /// <summary>The character index the message names, or -1 when it did not parse.</summary>
        public int Character { get; private init; } = -1;
        /// <summary>DME client indices to deliver to, ascending. Empty when dropped.</summary>
        public IReadOnlyList<int> Recipients { get; private init; } = Array.Empty<int>();
        public bool Relayed => Drop == SquadRequestDrop.None;

        public static string Name(SquadRequestDrop drop) => drop switch
        {
            SquadRequestDrop.NotInMatch => "not_in_match",
            SquadRequestDrop.NoSquadTable => "no_squad_table",
            SquadRequestDrop.BadSize => "bad_size",
            SquadRequestDrop.NotOwnSquad => "not_own_squad",
            SquadRequestDrop.GroupMismatch => "group_mismatch",
            SquadRequestDrop.NotSender => "not_sender",
            SquadRequestDrop.UnknownRequest => "unknown_request",
            SquadRequestDrop.RateLimited => "rate_limited",
            _ => "relayed",
        };

        /// <summary>Decide one squad request. Checks, in order: the sender is in a running match; the
        /// world has a relay table with the sender in it; the message has exactly its size, also by
        /// its own length field; it is addressed to the sender's own squad's group and nothing else; its
        /// wrapper names that group too; it names the sender's own character; the request is one the game
        /// knows; the sender is within its rate. A relayed request goes to every other member of that squad in a running match, never back to the sender, whose own
        /// client shows it already.</summary>
        /// <param name="firstSquad">The world's relay group of squad 0; <paramref name="lastSquad"/> of its last.</param>
        /// <param name="memberInMatch">Whether a table entry is a connected client in this running match.</param>
        public static SquadRequestDecision Decide(VoiceRelayTable table, int firstSquad, int lastSquad, int sender, GroupSend send,
            ReadOnlySpan<byte> app, bool senderInMatch, Func<VoiceGroupsMember, bool> memberInMatch, RateAllowance allowance, long nowMs)
        {
            bool parsed = SquadRequestMessage.TryParse(app, out var message);
            int request = parsed ? message.Request : -1, character = parsed ? message.Character : -1, squad = -1;
            SquadRequestDecision Refuse(SquadRequestDrop drop) => new SquadRequestDecision { Drop = drop, Squad = squad, Request = request, Character = character };

            if (!senderInMatch) return Refuse(SquadRequestDrop.NotInMatch);
            var source = table?.Find(sender);
            if (source == null) return Refuse(SquadRequestDrop.NoSquadTable);
            int own = SquadGroup(source, firstSquad, lastSquad);
            if (own >= 0) squad = own - firstSquad;
            if (!parsed) return Refuse(SquadRequestDrop.BadSize);
            if (own < 0 || send.Group != own) return Refuse(SquadRequestDrop.NotOwnSquad);
            if (message.Group != own) return Refuse(SquadRequestDrop.GroupMismatch);
            if (message.Character != sender) return Refuse(SquadRequestDrop.NotSender);
            if (!message.Known) return Refuse(SquadRequestDrop.UnknownRequest);
            if (!allowance.TryTake(RateKey(sender, message.Request), nowMs)) return Refuse(SquadRequestDrop.RateLimited);
            return new SquadRequestDecision
            {
                Squad = squad, Request = request, Character = character,
                Recipients = table.Members
                    .Where(member => member.PlayerId != sender && member.Side == source.Side &&
                        SquadGroup(member, firstSquad, lastSquad) == own && memberInMatch(member))
                    .Select(member => (int)member.PlayerId).OrderBy(id => id).ToArray(),
            };
        }

        /// <summary>A sender's key in its rate allowance. Waypoints count apart: a leader who moves a waypoint
        /// a few times must still be able to call a medic.</summary>
        static int RateKey(int sender, byte request) => request == SquadRequestMessage.Waypoint ? ~sender : sender;

        /// <summary>Give the next holder of this client index a full allowance.</summary>
        public static void Forget(RateAllowance allowance, int sender)
        {
            allowance.Forget(RateKey(sender, 0));
            allowance.Forget(RateKey(sender, SquadRequestMessage.Waypoint));
        }

        /// <summary>The relay group of a member's own squad, or -1 before it is placed. Gameplay lets
        /// every placed player transmit to its own squad's group and to no other squad's.</summary>
        static int SquadGroup(VoiceGroupsMember member, int firstSquad, int lastSquad)
        {
            foreach (int group in member.Transmit)
                if (group >= firstSquad && group <= lastSquad) return group;
            return -1;
        }
    }

    /// <summary>Counts of group sends that are neither voice nor squad requests, by message number (for a
    /// wrapped game message the inner one too) and size only, so an unknown message shows up without its
    /// content or its sender.</summary>
    public sealed class OtherGroupSends
    {
        /// <summary>Kinds counted apart; later ones share one count, so a client cannot grow the table.</summary>
        public const int MaxKinds = 32;
        public const long LogIntervalMs = 60_000;
        readonly Dictionary<(int message, int inner, int size), long> _kinds = new Dictionary<(int, int, int), long>();
        long _rest, _loggedMs;

        /// <summary>Count one send; <paramref name="message"/> is -1 when it could not be read, and
        /// <paramref name="inner"/> is -1 without a wrapped message. True when the counts are due a log line:
        /// a new kind at once, else at most one a minute.</summary>
        public bool Note(int message, int inner, int size, long nowMs)
        {
            var kind = (message, inner, size);
            bool known = _kinds.TryGetValue(kind, out long count), added = !known && _kinds.Count < MaxKinds;
            if (known || added) _kinds[kind] = count + 1;
            else _rest++;
            if (!added && nowMs - _loggedMs < LogIntervalMs) return false;
            _loggedMs = nowMs;
            return true;
        }

        public override string ToString() => string.Join(" ", _kinds.OrderBy(kind => kind.Key)
            .Select(kind => $"{(kind.Key.message < 0 ? "unreadable" : $"0x{kind.Key.message:X4}")}{(kind.Key.inner < 0 ? "" : $":0x{kind.Key.inner:X4}")}/{kind.Key.size}B={kind.Value}")
            .Concat(_rest == 0 ? Array.Empty<string>() : new[] { $"rest={_rest}" }));
    }
}
