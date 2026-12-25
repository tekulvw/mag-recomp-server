using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Threading;
using System.Threading.Tasks;
using RT.Models.MAG;

namespace Server.Medius
{
    public sealed partial class LocalDmeHost
    {
        sealed class QueuedJoin
        {
            public MagMlsSession Session;
            public MagJoinGameRequest Request;
            public string Account;
            public uint Character;
            public Func<bool> Connected;
            public Action<MagPluginClientMessage> Send;
            public Action<MagCharacterRecord> Notify;
            public MagPartyAdmissionMember[] Party;
            public Func<Func<bool>, bool> WithPartyOwnership;
            public Action<IReadOnlyList<MagJoinGameResponse>> CompleteParty;
            public readonly long Queued = System.Diagnostics.Stopwatch.GetTimestamp();
            public IEnumerable<string> Accounts => Party == null ? new[] { Account } : Party.Select(member => member.Session.AuthenticatedAccount);
            public bool Alive => Connected() && Session.State==MagMlsSession.SessionState.Ready &&
                !Session.IsExpired(DateTime.UtcNow) && Session.AuthenticatedAccount==Account && Session.CharacterId==Character;
        }
        IReadOnlyList<MagMatchProfile> _matchProfiles=Array.Empty<MagMatchProfile>();
        readonly MagPendingHumanQueue<QueuedJoin> _humanQueue=new();
        readonly CancellationTokenSource _matchmakingCancellation=new();
        Task _matchmakingWorker=Task.CompletedTask;
        MagMatchStartupPolicy _formationStartup;
        int[] _formationTeamMinima;
        // The operator's minima without the two-human floor. Only profiles the
        // worker fills with bots (bot_fill_v1) form under these.
        MagMatchStartupPolicy _botFillStartup;
        int[] _botFillTeamMinima;
        bool _anyBotFill;
        MagMatchProfile _formedProfile;
        string _formationId;
        bool _formationConfigured;
        bool _formationEverAdmitted;
        // The worker does not hold this formation any more: the world stream ended without a resume since it
        // was made, or the worker said so. No one is admitted into it; the next round forms another.
        bool _formationLost;
        DateTime _nextQueueNotice;
        DateTime _nextFormationAttempt;
        public bool UsesFactionMatchmaking => _matchProfiles.Count!=0;
        // The development profile pin (MagDevelopmentProfilePins); null leaves matchmaking unchanged.
        MagDevelopmentProfilePins _developmentPins;
        string _developmentWorld;
        string _developmentPinRefused;

        /// <summary>Opts this local world into the development profile pin under its world name
        /// (<see cref="MagDevelopmentProfilePins.MainWorld"/> or an extra world's admin name). Call before
        /// start; null <paramref name="pins"/> leaves the world unchanged.</summary>
        public void PinDevelopmentProfiles(MagDevelopmentProfilePins pins, string world)
        {
            if (pins == null) return;
            ArgumentException.ThrowIfNullOrEmpty(world);
            lock (_gate)
            {
                if (_started) throw new InvalidOperationException("Development profile pins must be set before the world starts.");
                _developmentPins = pins; _developmentWorld = world;
            }
        }

        // The last map per account, shared by the local worlds (MagMapHistory); null when repeats are not avoided.
        MagMapHistory _mapHistory;

        /// <summary>Has this world avoid giving a player the map they were last put on when it forms a new match,
        /// and record the map it admits each player to. Call before start; null leaves the world unchanged.</summary>
        public void AvoidMapRepeats(MagMapHistory history)
        {
            if (history == null) return;
            lock (_gate)
            {
                if (_started) throw new InvalidOperationException("Map history must be set before the world starts.");
                _mapHistory = history;
            }
        }

        // The last map of each queued human, by ticket, for a new formation (under _gate); null when repeats
        // are not avoided.
        IReadOnlyDictionary<string,string> QueuedLastMaps()
        {
            if (_mapHistory == null) return null;
            var maps = new Dictionary<string,string>(StringComparer.Ordinal);
            foreach (var entry in _humanQueue.Snapshot())
                if (_mapHistory.LastMap(entry.Owner) is { } map) maps[entry.Human.TicketId] = map;
            return maps;
        }

        // At the worker's hello: a pin must name a profile this world offers, or the world does not start.
        void CheckDevelopmentProfilePin()
        {
            if (_developmentPins == null) return;
            if (InRegistry) throw new IOException("Development profile pins are not served by a registry world.");
            string pin = _developmentPins.For(_developmentWorld);
            if (pin == null) { Logger.Info($"Development profile pin: world={_developmentWorld} none ({_developmentPins.Describe()})"); return; }
            if (!_matchProfiles.Any(profile => profile.ProfileId == pin))
                throw new IOException($"Development profile pin refused: world={_developmentWorld} profile={pin} is not an offered match profile; " +
                    $"offered: {(_matchProfiles.Count == 0 ? "none" : string.Join(", ", _matchProfiles.Select(profile => profile.ProfileId)))}.");
            Logger.Warn($"Development profile pin active: world={_developmentWorld} profile={pin} ({_developmentPins.Describe()})");
        }

        // The pin for the next formation, under _gate. A pin file changed to a profile this world does not
        // offer is logged once and pins nothing.
        string DevelopmentProfilePin()
        {
            string pin = _developmentPins?.For(_developmentWorld);
            if (pin == null || _matchProfiles.Any(profile => profile.ProfileId == pin)) return pin;
            if (_developmentPinRefused != pin)
            {
                _developmentPinRefused = pin;
                Logger.Error($"Development profile pin ignored: world={_developmentWorld} profile={pin} is not an offered match profile; " +
                    $"offered: {string.Join(", ", _matchProfiles.Select(profile => profile.ProfileId))}.");
            }
            return null;
        }

        void InitializeFactionMatchmaking(GameplayBridgeResponse hello)
        {
            bool enabled=hello.Capabilities.Contains("match_profiles_v1",StringComparer.Ordinal);
            // An Escalation world forms only through its worker's three-faction profiles.
            bool escalation=_gameType==MagMatchProfile.EscalationGameType;
            bool interdiction=_gameType==MagMatchProfile.InterdictionGameType;
            if(interdiction && (!enabled || hello.MatchProfiles.Count==0 || InRegistry ||
                hello.MatchProfiles.Any(p=>p.GameType!=MagMatchProfile.InterdictionGameType)))
                throw new IOException("An Interdiction world requires two-faction Interdiction profiles on a local 2.12 world.");
            if(!interdiction && hello.MatchProfiles.Any(p=>p.GameType==MagMatchProfile.InterdictionGameType))
                throw new IOException("Interdiction profiles require the opt-in Interdiction world (MAG_V212_INTERDICTION_GAMEPLAY_HOST).");
            if(!enabled && hello.MatchProfiles.Count==0&&!escalation)return;
            if(!enabled || _applicationId!=20231 || hello.MatchProfiles.Count==0)
                throw new IOException("Incomplete retail match-profile capability.");
            // Three-faction (Escalation) rows need a 2.12 world; registry worlds serve the v1.0 protocol.
            if(InRegistry&&hello.MatchProfiles.Any(p=>p.ThreeFaction))
                throw new IOException("Three-faction match profiles are not served by a registry world.");
            // The Escalation world serves only three-faction rows, and only it serves them: a type-4 join
            // reaches no other world, so a row elsewhere could never form and one here would never fill.
            if(hello.MatchProfiles.Any(p=>p.ThreeFaction!=escalation))
                throw new IOException(escalation
                    ? "An Escalation world's worker must advertise only three-faction match profiles."
                    : "Three-faction match profiles need the Escalation world (MAG_V212_ESCALATION_GAMEPLAY_HOST).");
            // A partial-pair world (a standalone test world) serves only the pairs its worker advertises.
            if(!(_options.PartialFactionPairs&&!InRegistry))
            foreach(var mode in hello.MatchProfiles.Where(p=>!p.ThreeFaction).Select(p=>p.GameType).Distinct())
                for(byte a=0;a<3;a++)for(byte d=0;d<3;d++)if(a!=d &&
                    !hello.MatchProfiles.Any(p=>p.GameType==mode&&p.AttackingFaction==a&&p.DefendingFaction==d))
                    throw new IOException("Faction matchmaking requires every ordered faction pair for each advertised mode.");
            if(hello.MatchProfiles.Any(p=>p.BotFill)&&!hello.SupportsBotFill)
                throw new IOException("Bot-filled match profiles require the bot_fill_v1 capability.");
            // Two per-side minima, or an Escalation world's three per-faction minima (Valor, Raven,
            // S.V.E.R.), which each map puts in its own team order (StartupFor, MinimaFor).
            int teams=escalation?3:2;
            var configured=_options.MinimumPlayersPerTeam?.ToArray()??Enumerable.Repeat(1,teams).ToArray();
            if(configured.Length!=teams||configured.Any(n=>n<0))throw new IOException($"Matchmaking requires {teams} nonnegative human team minima.");
            _formationTeamMinima=MagFactionMatchmaking.FormationMinima(null,configured);
            _formationStartup=new MagMatchStartupPolicy(Math.Max(teams,_minimumPlayers),_maximumPlayers,_formationTeamMinima);
            _botFillTeamMinima=configured.ToArray();
            _botFillStartup=new MagMatchStartupPolicy(Math.Max(1,_minimumPlayers),_maximumPlayers,_botFillTeamMinima);
            // A world above 64 Characters is offered only where the operator allows that size.
            IReadOnlyList<MagMatchProfile> profiles = Array.AsReadOnly(hello.MatchProfiles.Where(profile =>
                !profile.LargeWorld || profile.MaximumPlayers <= _options.WorldCapacity).ToArray());
            if (profiles.Count != hello.MatchProfiles.Count)
                Logger.Info($"Gameplay world capacity {_options.WorldCapacity}: {hello.MatchProfiles.Count - profiles.Count} larger match profile(s) not offered.");
            if (!InRegistry && _options.PartialFactionPairs)
            {
                // A partial-pair world offers only rows whose factions the operator allows (the main
                // world's MagAllowedFactions), the list character creation and the MAPS faction mask read.
                var allowed = Array.AsReadOnly(profiles.Where(profile => profile.TeamFactions.All(_allowedFactions.Contains)).ToArray());
                if (allowed.Count == 0)
                    throw new IOException("No advertised match profile is served by the allowed factions.");
                if (allowed.Count != profiles.Count)
                    Logger.Warn($"Allowed factions {string.Join(",", _allowedFactions.OrderBy(f => f))}: {profiles.Count - allowed.Count} match profile(s) not offered.");
                profiles = allowed;
            }
            if (InRegistry)
            {
                profiles = Array.AsReadOnly(profiles.Where(profile =>
                    _allowedFactions.Contains(profile.AttackingFaction) && _allowedFactions.Contains(profile.DefendingFaction) &&
                    profile.HumanCapacity >= StartupFor(profile).MinimumPlayers &&
                    MinimaFor(profile).All(minimum => minimum <= profile.HumanTeamCapacity) &&
                    (long)profile.HumanTeamCapacity * 2 >= StartupFor(profile).MinimumPlayers).ToArray());
            }
            _anyBotFill = profiles.Any(profile => profile.BotFill);
            _matchProfiles = _supportsPartyReservations ? profiles : Array.AsReadOnly(profiles.Select(profile => profile with { SquadCapacity = null, SquadCounts = null }).ToArray());
        }
        // A three-faction profile takes the per-faction minima in its own team order, so configure_match
        // names them by team (level slot), as the worker counts them.
        MagMatchStartupPolicy StartupFor(MagMatchProfile profile)
        {
            var policy = profile?.BotFill == true ? _botFillStartup : _formationStartup;
            return profile?.ThreeFaction == true && policy != null
                ? new MagMatchStartupPolicy(policy.MinimumPlayers, policy.MaximumPlayers, MagFactionMatchmaking.TeamMinima(profile, policy.MinimumPerTeam))
                : policy;
        }
        int[] MinimaFor(MagMatchProfile profile) =>
            MagFactionMatchmaking.TeamMinima(profile, profile?.BotFill == true ? _botFillTeamMinima : _formationTeamMinima);
        // Placement planning applies the per-profile floor itself, so a worker
        // with bot-filled profiles reports the operator's unfloored minima.
        MagMatchStartupPolicy PlacementStartup => _anyBotFill ? _botFillStartup : _formationStartup;
        int[] PlacementTeamMinima => _anyBotFill ? _botFillTeamMinima : _formationTeamMinima;
        bool RequestedModeIsCurrent(uint mode)
        {
            lock (_gate) return UsesFactionMatchmaking
                ? _formedProfile != null && _formationConfigured && mode == (uint)_formedProfile.GameType
                : mode == (uint)_gameType;
        }

        public static bool MatchesFormationAcknowledgement(GameplayBridgeResponse reply,string formation,MagMatchProfile profile)
        {
            var selected=reply?.SelectedMatch;
            return reply?.Ok==true&&selected!=null&&selected.FormationId==formation&&selected.Selects(profile);
        }

        /// <summary>Records intent and returns immediately; MLS keeps processing keepalives/cancel.</summary>
        public void QueueJoin(MagMlsSession session,MagJoinGameRequest request,
            Action<MagPluginClientMessage> send,Func<bool> connected,Action<MagCharacterRecord> notify=null)
        {
            var rejection=!UsesFactionMatchmaking?"faction_matchmaking_disabled":
                JoinRequestRejection(request,true,mode=>_matchProfiles.Any(p=>(uint)p.GameType==mode))??HostJoinSessionRejection(session)??
                (!connected()?"lobby_disconnected":null);
            if(rejection!=null)
            {
                LogJoinRejection(rejection,request);
                send(JoinResponse(request.TransactionId, InRegistry && rejection == "host_not_ready" ? (byte)6 : (byte)2, Result212For(rejection)));
                return;
            }
            try
            {
                var character=_store.ReadForAccount(session.AuthenticatedAccount).SingleOrDefault(c=>c.Id==session.CharacterId);
                if(character==null||character.Faction>2){send(JoinResponse(request.TransactionId,2));return;}
                // A standalone world places a faction only in a pair it serves; with every pair
                // advertised this never refuses. Waiting for a pair that never forms would hang.
                if(!InRegistry&&!_matchProfiles.Any(p=>(uint)p.GameType==request.Value&&p.Serves(character.Faction)))
                {
                    LogJoinRejection($"faction_not_served faction={character.Faction}",request);
                    send(JoinResponse(request.TransactionId,2,MagJoinResult212.FactionNotSupported));
                    return;
                }
                var queued=new QueuedJoin {Session=session,Request=request,Account=session.AuthenticatedAccount,
                    Character=session.CharacterId,Connected=connected,Send=send,Notify=notify};
                byte result = 0; var result212 = MagJoinResult212.Failed;
                lock(_gate)
                {
                    // Validation and the store read can race a replacement on
                    // another MLS session. Never let its stale Put replace the
                    // newer account ticket after cancellation already ran.
                    if (!queued.Alive) return;
                    if(!ReadyForAdmission) { result = 6; result212 = MagJoinResult212.QueueDisabled; }
                    // Already in this world's match: not a full game, so 2.12 gets the generic refusal.
                    else if(_reservations.Values.Any(r=>IsLiveCohort(r)&&r.Account==queued.Account&&r.TerminalMatchId==null))
                        result = 6;
                    else if (InRegistry && (_formedProfile == null ||
                        request.Value != (uint)_formedProfile.GameType ||
                        (character.Faction != _formedProfile.AttackingFaction && character.Faction != _formedProfile.DefendingFaction)))
                        result = 6;
                    else _humanQueue.Put(queued.Account,(int)request.Value,character.Faction,queued);
                }
                if (result != 0) { send(JoinResponse(request.TransactionId, result, result212)); return; }
                // The registry stages and forwards a batch synchronously, then
                // starts the worker on its next world tick.
                if (InRegistry) return;
                SendQueueNotices(true);
                StartMatchmakingPump();
            }
            catch(Exception e) when(e is IOException||e is InvalidDataException||e is UnauthorizedAccessException||e is ArgumentException||e is InvalidOperationException)
            {send(JoinResponse(request.TransactionId,2));}
        }
        public void CancelQueuedJoin(MagMlsSession session) => CancelQueuedJoinCore(session, null);

        public void CancelQueuedJoin(MagMlsSession session, MagJoinGameRequest expectedRequest)
        {
            ArgumentNullException.ThrowIfNull(expectedRequest);
            CancelQueuedJoinCore(session, expectedRequest);
        }

        void CancelQueuedJoinCore(MagMlsSession session, MagJoinGameRequest expectedRequest)
        {
            if(session==null)return;
            lock(_gate)
            {
                var ticket = _humanQueue.Snapshot().FirstOrDefault(e => ReferenceEquals(e.Value.Session, session) &&
                    (expectedRequest == null || ReferenceEquals(e.Value.Request, expectedRequest)));
                if(ticket!=null)_humanQueue.Remove(ticket);
            }
            // A cancel can race the successful join reply. Release only this
            // session's still-unclaimed reservation, never an active human.
            _ = ReleaseCancelledQueueAdmissionAsync(session, expectedRequest);
        }
        async Task ReleaseCancelledQueueAdmissionAsync(MagMlsSession session, MagJoinGameRequest expectedRequest)
        {
            try
            {
                Task release=null;
                lock(_gate)
                {
                    var pending=_reservations.Values.FirstOrDefault(r=>IsLiveCohort(r)&&r.Account==session.AuthenticatedAccount&&
                        r.CharacterId == session.CharacterId && r.Client.SessionKey == session.SessionKey && !r.Claimed &&
                        (expectedRequest == null || OwnsQueueRequest(r, session, expectedRequest)));
                    if(pending!=null){pending.ReleaseReason="queued_join_cancelled";release=ReleaseAsync(pending);}
                }
                if(release!=null)await release;
            }
            catch(Exception e){Logger.Error($"Queued cancellation cleanup: {e.GetType().Name}");}
        }
        static bool OwnsQueueRequest(Reservation reservation, MagMlsSession session, MagJoinGameRequest request) =>
            ReferenceEquals(reservation.QueueSession, session) && ReferenceEquals(reservation.QueueRequest, request);
        void PurgeHumanQueue()
        {
            foreach(var ticket in _humanQueue.Snapshot())if(!ticket.Value.Alive)_humanQueue.Remove(ticket);
        }
        void AddQueuedStatus(MagServerStatusResponse status)
        {
            if(!UsesFactionMatchmaking)return;
            PurgeHumanQueue();
            status.MinimumPlayers=Enumerable.Repeat((uint)PlacementStartup.MinimumPlayers,status.MinimumPlayers.Length).ToArray();
            foreach(var ticket in _humanQueue.Snapshot())if(!_reservations.Values.Any(r=>IsLiveCohort(r)&&r.Accepted&&
                r.Account==ticket.Value.Account&&r.CharacterId==ticket.Value.Character))
                status.QueueSizes[ticket.Human.GameType*3+ticket.Human.Faction] += (uint)ticket.Human.Size;
            if(ReadyForAdmission)
                foreach(var profile in _matchProfiles)
                    foreach(var faction in profile.TeamFactions)status.QueueEnabled[profile.GameType*3+faction]=true;
        }
        void SendQueueNotices(bool force=false)
        {
            MagPendingHumanQueue<QueuedJoin>.Entry[] tickets;var counts=new uint[Mag212LobbyTranslation.LobbySlots(_gameType)];
            lock(_gate)
            {
                if(!UsesFactionMatchmaking||_disposed||(!force&&DateTime.UtcNow<_nextQueueNotice))return;
                _nextQueueNotice=DateTime.UtcNow.AddSeconds(5);PurgeHumanQueue();tickets=_humanQueue.Snapshot().ToArray();
                foreach(var ticket in tickets)counts[ticket.Human.GameType*3+ticket.Human.Faction]++;
            }
            foreach(var ticket in tickets)lock(_gate)if(_humanQueue.IsCurrent(ticket)&&ticket.Value.Alive)
                ticket.Value.Send(new MagRetailJoinGameUpdate {
                    TransactionId=ticket.Value.Request.TransactionId,Success=true,
                    // Local compatibility policy: installed MAG callback ignores this
                    // raw enum; the original consumer still refreshes its30s timeout.
                    QueuedType=0,QueueSizes=(uint[])counts.Clone()});
        }
        // Called with _gate held: the most humans a standalone formation may take
        // with the free DME ports, or 0 when its minima no longer fit.
        int StandaloneHumanMaximum(int minimumPlayers,int[] minima)
        {
            int maximum=Math.Min(_maximumPlayers,_portBudget.Available);
            if(maximum>=minimumPlayers&&minima.Sum()<=maximum)return maximum;
            LogPortHold($"Faction formation held: reason=dme_port_capacity minimum={minimumPlayers}");
            return 0;
        }
        DateTime _nextPortHoldLog;
        /// <summary>At most one port-capacity hold line per 30 seconds per world.</summary>
        void LogPortHold(string message)
        {
            var now=DateTime.UtcNow;
            lock(_gate){if(now<_nextPortHoldLog)return;_nextPortHoldLog=now.AddSeconds(30);}
            Logger.Warn($"{message} {_portBudget.Describe()}");
        }
        void StartMatchmakingPump()
        {
            lock(_gate)
            {
                if (!UsesFactionMatchmaking || !_matchmakingWorker.IsCompleted) return;
                if (InRegistry)
                {
                    if (_registryBatchDepth > 0) return;
                    PurgeHumanQueue();
                    if (_registryFormationStaged && _humanQueue.Count == 0) ResetFormation();
                }
                if (!ReadyForAdmission || DateTime.UtcNow < _nextFormationAttempt || _humanQueue.Count == 0) return;
                _matchmakingWorker=Task.Run(PumpFactionMatchmakingAsync);
            }
        }
        void ResetFormation()
        {
            _formedProfile = null;
            _formationId = null;
            _formationConfigured = false;
            _formationAdmissionEpoch = null;
            _formationEverAdmitted = false;
            _formationLost = false;
            _registryFormationStaged = false;
            _registryExpectedParties = 0;
        }
        void AbandonRegistryFormation()
        {
            MagPendingHumanQueue<QueuedJoin>.Entry[] abandoned;
            lock (_gate)
            {
                abandoned = _humanQueue.Snapshot().ToArray();
                foreach (var ticket in abandoned) _humanQueue.Remove(ticket);
                ResetFormation();
            }
            foreach (var ticket in abandoned.Where(ticket => ticket.Value.Alive))
                if (ticket.Value.Party != null) ticket.Value.CompleteParty(null);
                else ticket.Value.Send(JoinResponse(ticket.Value.Request.TransactionId, 6));
        }
        async Task PumpFactionMatchmakingAsync()
        {
            try
            {
                MagPendingHumanQueue<QueuedJoin>.Entry[] waiting;
                lock(_gate){PurgeHumanQueue();waiting=_humanQueue.Snapshot().ToArray();}
                foreach(var ticket in waiting)
                {
                    Task release;
                    lock(_gate)
                    {
                        if(!ReadyForAdmission||!_humanQueue.IsCurrent(ticket)||!ticket.Value.Alive)continue;
                        release = ticket.Value.Party == null ? ReleasePriorResultsAsync(ticket.Value.Account,ticket.Value.Character) : Task.CompletedTask;
                    }
                    await release;
                }
                MagMatchProfile profile;string formation;
                lock(_gate)
                {
                    PurgeHumanQueue();
                    if(!ReadyForAdmission||_pendingReleases.Values.Any(p=>!IsResultsCohort(p.Reservation))||
                        (!_independentMatchCohorts&&_reservations.Values.Any(r=>r.TerminalMatchId!=null)))return;
                    if(!InRegistry && (_admissionTerminal||((_formationEverAdmitted||_formationLost)&&!_reservations.Values.Any(IsLiveCohort))))ResetFormation();
                    if(_formedProfile==null)
                    {
                        if (InRegistry) return;
                        // A standalone world owns every DME port; registry placement
                        // applies the shared cap before forwarding tickets.
                        int maximum=StandaloneHumanMaximum(PlacementStartup.MinimumPlayers,PlacementTeamMinima);
                        if(maximum==0)return;
                        string pin=DevelopmentProfilePin();
                        var selection=MagFactionMatchmaking.Select(_humanQueue.Snapshot().Select(e=>e.Human).ToArray(),
                            _matchProfiles,PlacementStartup.MinimumPlayers,maximum,PlacementTeamMinima,RandomNumberGenerator.GetInt32,
                            preferQueuedOpponent:_options.GameplayProtocol==1793,pinnedProfileId:pin,lastMaps:QueuedLastMaps());
                        if(selection==null)return;
                        if(!AdvanceTerminalCohort())return;
                        _formedProfile=selection.Profile;_formationId=Id();
                        if(pin!=null)Logger.Warn(selection.Profile.ProfileId==pin
                            ? $"Development profile pin formed: world={_developmentWorld} profile={pin} formation={_formationId}"
                            : $"Development profile pin not used: world={_developmentWorld} pin={pin} formed={selection.Profile.ProfileId} " +
                              $"formation={_formationId} (the oldest queued human's faction is not served by the pin, or it cannot form yet)");
                    }
                    profile=_formedProfile;formation=_formationId;
                }
                if(!_formationConfigured)
                {
                    lock (_gate) if (!ReadyForAdmission || _matchmakingCancellation.IsCancellationRequested) return;
                    var reply=await _bridge.RequestControlAsync(new {v=2,request_id=Id(),op="select_match_profile",formation_id=formation,profile_id=profile.ProfileId});
                    if(!MatchesFormationAcknowledgement(reply,formation,profile))
                    {
                        bool refused = reply != null && !reply.Ok && reply.Failure == GameplayBridgeFailure.None;
                        lock (_gate)
                        {
                            _nextFormationAttempt=DateTime.UtcNow.AddSeconds(1);
                            if (refused && !InRegistry) ResetFormation();
                        }
                        if (refused && InRegistry) AbandonRegistryFormation();
                        return; // An uncertain selection is retried with the SAME formation identity.
                    }
                    lock(_gate)if(!ReadyForAdmission||_matchmakingCancellation.IsCancellationRequested)return;
                    var startup=StartupFor(profile).WithProfileMaximum(profile.HumanCapacity);
                    if(!await _bridge.RequestAsync(startup.ConfigureRequest(Id(),_applicationId,_options.GameplayProtocol)))
                    {lock(_gate)_nextFormationAttempt=DateTime.UtcNow.AddSeconds(1);return;}
                    lock(_gate){if(!ReadyForAdmission||_matchmakingCancellation.IsCancellationRequested)return;_formationAdmissionEpoch = reply.SelectedMatch.AdmissionEpoch; _formationConfigured=true;}
                }
                MagPendingHumanQueue<QueuedJoin>.Entry[] cohort;
                bool lateParty = false;
                lock(_gate)
                {
                    PurgeHumanQueue();
                    if(!ReadyForAdmission||_matchmakingCancellation.IsCancellationRequested)return;
                    if (InRegistry && _admissionTerminal)
                        cohort = null;
                    else if(!_reservations.Values.Any(IsLiveCohort))
                    {
                        int maximum=InRegistry?_maximumPlayers:StandaloneHumanMaximum(StartupFor(profile).MinimumPlayers,MinimaFor(profile));
                        var selection=maximum==0?null:MagFactionMatchmaking.ForProfile(_humanQueue.Snapshot().Select(e=>e.Human).ToArray(),profile,
                            StartupFor(profile).MinimumPlayers,maximum,MinimaFor(profile));
                        if (selection == null)
                        {
                            if (!InRegistry) { ResetFormation(); return; }
                            cohort = null;
                        }
                        else
                        {
                            var ids=selection.Players.Select(p=>p.TicketId).ToHashSet(StringComparer.Ordinal);
                            cohort=_humanQueue.Snapshot().Where(e=>ids.Contains(e.Human.TicketId)).OrderByDescending(e=>e.Human.Size).ToArray();
                            if (InRegistry && cohort.Count(ticket => ticket.Value.Party != null) != _registryExpectedParties)
                                cohort = null;
                        }
                    }
                    else if (InRegistry && _humanQueue.Snapshot().FirstOrDefault(e => e.Value.Party != null) is { } waitingParty)
                    {
                        // A forwarded party enters the running match alone and
                        // atomically; solos wait for the next pass.
                        cohort = new[] { waitingParty };
                        lateParty = true;
                    }
                    else
                    {
                        // Late admission preserves the chosen pair and observes
                        // existing per-side occupancy before considering a ticket.
                        cohort=_humanQueue.Snapshot().Where(e=>e.Human.Size==1&&e.Human.GameType==profile.GameType&&
                            profile.Serves(e.Human.Faction)&&
                            _reservations.Values.Count(r=>IsLiveCohort(r)&&r.Faction==e.Human.Faction)<profile.HumanTeamCapacity)
                            .Take(_reservations.Values.Count(IsLiveCohort)<Math.Min(_maximumPlayers,profile.HumanCapacity)&&
                                (InRegistry||_portBudget.Available>0)?1:0).ToArray();
                    }
                }
                if (cohort == null) { AbandonRegistryFormation(); return; }
                var parties = cohort.Where(ticket => ticket.Value.Party != null).ToArray();
                if (parties.Length != 0)
                {
                    if (!await AdmitRegistryPartiesAsync(parties, profile, formation, lateParty))
                    {
                        if (lateParty)
                        {
                            // Never abandon a running match for one refused party.
                            // Its registry ticket is already returned for placement.
                            lock (_gate)
                            {
                                foreach (var party in parties) _humanQueue.Remove(party);
                                _nextLatePartyAttempt = DateTime.UtcNow + LatePartyBackoff;
                            }
                            return;
                        }
                        lock (_gate) _nextFormationAttempt = DateTime.UtcNow.AddSeconds(1);
                        AbandonRegistryFormation();
                        return;
                    }
                    lock (_gate) foreach (var party in parties) _humanQueue.Remove(party);
                }
                foreach(var ticket in cohort)
                {
                    bool TicketCurrent() => _humanQueue.IsCurrent(ticket) && ticket.Value.Alive;
                    // A lost formation's players stay queued: the next pump forms their match on the worker that answers now.
                    lock(_gate)if(!ReadyForAdmission||(!InRegistry&&_formationLost)||_matchmakingCancellation.IsCancellationRequested||!TicketCurrent())continue;
                    if (ticket.Value.Party != null) continue;
                    var reply=await JoinAsync(ticket.Value.Session,ticket.Value.Request,ticket.Value.Notify,TicketCurrent);
                    bool current;lock(_gate){current=_humanQueue.IsCurrent(ticket)&&ticket.Value.Alive;
                        if(InRegistry||reply.Result!=6||!current)_humanQueue.Remove(ticket);
                        if(reply.Result==0){_formationEverAdmitted=true;_registryFormationStaged=false;
                            // Late joiners too: this is the map they are on now.
                            if(current)_mapHistory?.Record(ticket.Owner,MagFactionMatchmaking.MapKeys(_matchProfiles)[profile.ProfileId]);}}
                    // The registry owns its players' queue and records their whole wait.
                    if(!InRegistry&&current&&reply.Result==0)
                        MagMetrics.Shared.QueueWait(ticket.Human.GameType,System.Diagnostics.Stopwatch.GetElapsedTime(ticket.Value.Queued));
                    if(!current&&reply.Result==0)
                    {
                        await ReleaseCancelledQueueAdmissionAsync(ticket.Value.Session, ticket.Value.Request);
                    }
                    else if (current && InRegistry)
                    {
                        bool send;
                        lock (_gate) send = !_disposed && ticket.Value.Alive && (reply.Result != 0 ||
                            _reservations.Values.Any(r => IsLiveCohort(r) && !r.Invalidated &&
                                OwnsQueueRequest(r, ticket.Value.Session, ticket.Value.Request)));
                        if (send) ticket.Value.Send(reply);
                    }
                    else if(current&&reply.Result!=6)lock(_gate)
                    {
                        if(!_disposed&&ticket.Value.Alive&&(reply.Result!=0||_reservations.Values.Any(r=>
                            IsLiveCohort(r)&&r.Account==ticket.Value.Account&&r.CharacterId==ticket.Value.Character&&
                            r.Client.SessionKey==ticket.Value.Session.SessionKey&&!r.Invalidated)))ticket.Value.Send(reply);
                    }
                }
            }
            catch(Exception e){Logger.Error($"Faction matchmaking stopped this attempt: {e.GetType().Name}");lock(_gate)_nextFormationAttempt=DateTime.UtcNow.AddSeconds(1);}
        }
        async Task StopFactionMatchmakingAsync()
        {
            _matchmakingCancellation.Cancel();Task worker;
            lock(_gate){foreach(var q in _humanQueue.Snapshot())_humanQueue.Remove(q);worker=_matchmakingWorker;}
            try{await worker.WaitAsync(TimeSpan.FromSeconds(5));}
            catch(TimeoutException){Logger.Error("Faction matchmaking disposal exceeded its bounded bridge deadline.");}
        }
    }
}
