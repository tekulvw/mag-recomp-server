using System;
using System.Collections.Generic;
using System.Linq;
using RT.Models;
using Server.Dme;
using DmeClient = Server.Dme.Models.ClientObject;

namespace Server.Medius
{
    // Squad requests for this world (docs/superpowers/specs/2026-11-25-voice-relay-design.md, "Squad
    // requests"). On unless MAG_SQUAD_REQUESTS=0, with or without the voice relay. The squads come from
    // the same voice_groups table, so the worker must run with voice_routing. Voice mutes and bans do not
    // apply: a request carries no speech, only one of a few fixed messages.
    public sealed partial class LocalDmeHost
    {
        /// <summary>A sender may make this many requests at once, then one more every
        /// <see cref="SquadRequestRefillMs"/>; its waypoints have the same allowance of their own.</summary>
        const int SquadRequestBurst = 4, SquadRequestRefillMs = 2_500;
        /// <summary>This many lines are logged at once, then one more every <see cref="SquadRequestLogRefillMs"/>,
        /// for relayed requests and for each reason to refuse one apart, so a flood of one kind hides no
        /// other; each line says how many of its kind were skipped before it.</summary>
        const int SquadRequestLogBurst = 20, SquadRequestLogRefillMs = 10_000;

        readonly SquadRequestOptions _squadRequestOptions = SquadRequestOptions.Current;
        readonly RateAllowance _squadRequestAllowance = new RateAllowance(SquadRequestBurst, SquadRequestRefillMs);
        readonly RateAllowance _squadRequestLog = new RateAllowance(SquadRequestLogBurst, SquadRequestLogRefillMs);
        readonly OtherGroupSends _otherGroupSends = new OtherGroupSends();
        readonly long[] _squadRequestLinesSkipped = new long[Enum.GetValues<SquadRequestDrop>().Length];

        /// <summary>The relay groups of this world's first and last squad.</summary>
        (int first, int last) SquadGroups => (VoiceGroupNumbers.FirstSquad, VoiceGroupNumbers.LastSquad);

        /// <summary>Group sends that were neither voice nor squad requests, by message number and size.</summary>
        public string OtherGroupSendCounts { get { lock (_gate) return _otherGroupSends.ToString(); } }

        /// <summary>Relay one squad request to the rest of the sender's squad. One-off, so it goes over TCP,
        /// where it cannot be lost, not over UDP like voice.</summary>
        void RelaySquadRequest(DmeClient sender, string transport, byte[] body, GroupSend send)
        {
            lock (_gate)
            {
                var reservation = sender == null ? null : Find(sender);
                var app = body.AsSpan(send.AppOffset);
                bool InMatch(Reservation r, VoiceGroupsMember entry) => r != null && r.TerminalMatchId == null && BoundForVoice(r, r.Client) &&
                    r.Client.DmeWorld == sender.DmeWorld &&
                    (entry == null || (r.Client.DmeId == entry.PlayerId && string.Equals(r.Id, entry.ReservationId, StringComparison.Ordinal)));
                Reservation Member(VoiceGroupsMember entry) => _reservations.TryGetValue(entry.ReservationId, out var r) && InMatch(r, entry) ? r : null;
                var (first, last) = SquadGroups;
                long now = Environment.TickCount64;
                var decision = SquadRequestDecision.Decide(_voiceTable, first, last, sender?.DmeId ?? -1, send, app,
                    InMatch(reservation, _voiceTable?.Find(sender?.DmeId ?? -1)), member => Member(member) != null, _squadRequestAllowance, now);
                if (decision.Relayed && decision.Recipients.Count > 0)
                {
                    var message = SquadRequestMessage.Build(sender.DmeId, body, send);
                    foreach (int id in decision.Recipients) Member(_voiceTable.Find(id))?.Client.EnqueueTcp(message);
                }
                LogSquadRequest(decision, sender?.DmeId ?? -1, transport, send, now,
                    others: decision.Relayed ? _reservations.Values.Count(r => InMatch(r, null)) - 1 - decision.Recipients.Count : 0);
            }
        }

        /// <summary>One line per request, rate limited. No names, accounts or addresses; a refused
        /// character is given by its in-match index.</summary>
        void LogSquadRequest(SquadRequestDecision decision, int sender, string transport, GroupSend send, long now, int others)
        {
            ref long skipped = ref _squadRequestLinesSkipped[(int)decision.Drop];
            if (!_squadRequestLog.TryTake((int)decision.Drop, now)) { skipped++; return; }
            string what = $"{StreamScope} squad={(decision.Squad < 0 ? "none" : decision.Squad)} request={(decision.Request < 0 ? "none" : SquadRequestMessage.Name(decision.Request))}";
            if (decision.Relayed) Logger.Info($"Squad request: {what} receivers={decision.Recipients.Count} others={others} via={transport} skipped={skipped}");
            else Logger.Warn($"Squad request refused: {what} reason={SquadRequestDecision.Name(decision.Drop)} group={send.Group} size={send.AppLength} " +
                $"{(decision.Drop == SquadRequestDrop.NotSender ? $"sender={sender} character={decision.Character} " : "")}via={transport} skipped={skipped}");
            skipped = 0;
        }

        /// <summary>Count a group send that is neither voice nor a squad request. It goes no further.</summary>
        void NoteOtherGroupSend(int message, int inner, int size)
        {
            lock (_gate)
                if (_otherGroupSends.Note(message, inner, size, Environment.TickCount64))
                    Logger.Info($"Group sends not relayed: {StreamScope} {_otherGroupSends}");
        }
    }
}
