using Newtonsoft.Json;
using Org.BouncyCastle.Math;
using RT.Cryptography;
using RT.Models;
using RT.Models.MAG;
using Server.Common.Stream;
using Server.Common;
using Server.Medius;

// All values below are synthetic examples, constructed in memory. No game,
// account, packet capture, catalog export or live service is used by these tests.
int passed = 0;
void Check(bool condition, string message)
{
    if (!condition) throw new Exception(message);
}
void Throws<T>(Action action) where T : Exception
{
    try { action(); }
    catch (T) { return; }
    throw new Exception("Expected " + typeof(T).Name);
}
void Test(string name, Action action)
{
    if (args.Length != 0 && !args.Any(filter => name.Contains(filter, StringComparison.OrdinalIgnoreCase))) return;
    action();
    Console.WriteLine("PASS " + name);
    passed++;
}

Test("2.12 career connection warnings", LeadershipProgressionChecks.CareerConnectionWarnings);
Test("2.12 career percentile boundaries", LeadershipProgressionChecks.PercentileBoundaries);
Test("2.12 career kill/death values and exact percentiles", LeadershipProgressionChecks.KillDeath);
Test("postgres 2.12 career kill/death precision", LeadershipProgressionChecks.KillDeathPrecision);
Test("postgres 2.12 career percentile isolation", LeadershipProgressionChecks.PercentileIsolation);
Test("postgres 2.12 career percentile recovery", LeadershipProgressionChecks.PercentileRecovery);
Test("postgres 2.12 career percentile capacity", LeadershipProgressionChecks.PercentileCapacity);
Test("postgres 2.12 career percentile scale", LeadershipProgressionChecks.PercentileScale);
Test("2.12 career statistics login burst", CareerStatisticsChecks.Logins);
Test("2.12 career statistics download over loopback", CareerStatisticsChecks.Download);
Test("2.12 career statistics host settlement after release", LeadershipProgressionChecks.CareerAfterRelease);
Test("2.12 career statistics strict reward envelopes", CareerStatisticsChecks.Bridge);
Test("2.12 career statistics bounded JSON replay", CareerStatisticsChecks.JsonBound);
Test("2.12 career statistics replay, restart and isolation", CareerStatisticsChecks.Run);
Test("2.12 login reply 0x0031 field offsets and round trip", LoginReply212Checks.ReplyOffsets);
Test("2.12 issued login reply carries the MLS keys at their offsets", LoginReply212Checks.IssuedReply);
Test("2.12 login request 0x0030 field offsets", LoginReply212Checks.RequestOffsets);
Test("2.12 Armory, player-card, nominations and respec IDs keep 1740 bodies", Ids212PostLoginChecks.WireIds);
Test("2.12 MLS answers Armory, player-card and respec requests under 1793 IDs", Ids212PostLoginChecks.Session);
Test("2.12 payload capture is off by default and limited to 1793 sessions", PayloadCapture212Checks.OffByDefault);
Test("2.12 payload capture redacts tickets and logins and masks RSA headers", PayloadCapture212Checks.Redaction);
Test("2.12 payload capture writes per-role daily JSON Lines under a size cap", PayloadCapture212Checks.Files);
Test("2.12 payload capture disables itself on IO failure without throwing", PayloadCapture212Checks.IoFailure);
Test("2.12 MLS answers the repeated sign-in and clan queries after login", Mls212PostLoginChecks.Sequence);
Test("2.12 MLS sign-in refusals answer and 1740 MLS is unchanged", Mls212PostLoginChecks.Refusals);
Test("2.12 MLS answers wallet and server status and records unlocks after sign-in", Mls212PostLoginChecks.PostSignIn);
Test("2.12 MLS refuses a queue join without a lobby and takes a cancel", Mls212PostLoginChecks.QueueRefusal);
Test("2.12 join path translates queue requests for the v1.0 lobby", Join212Checks.Requests);
Test("2.12 join path writes lobby replies in the 2.12 forms", Join212Checks.Replies);
Test("2.12 join refusals use the client's own result list; v1.0 results are unchanged", Join212Checks.Refusals);
Test("2.12 join path names protocol 1793 in configure_match only for a 2.12 world", Join212Checks.ConfigureMatch);
Test("2.12 DLC join guard reads the owned products from 0x0257", Dlc212JoinGuardChecks.Parse);
Test("2.12 DLC join guard keeps only the owned indices and no identity bytes", Dlc212JoinGuardChecks.Session);
Test("2.12 DLC join guard refuses add-on modes without the pack with result 8", Dlc212JoinGuardChecks.Joins);
Test("2.12 DLC join guard switch is on unless 0", Dlc212JoinGuardChecks.Switch);
Test("2.12 offline clan requests keep direction and profile", Clan212WireChecks.Requests);
Test("2.12 offline clan response bodies preserve inverse-reader limits", Clan212WireChecks.ResponseBodies);
Test("2.12 clan replies stay the accepted no-clan bytes (status 9, never 10)", Clan212WireChecks.LiveReplyPins);
Test("2.12 offline queue request and response fields", Queue212WireChecks.Requests);
Test("2.12 offline queue update and confirm fields", Queue212WireChecks.UpdatesAndConfirm);
Test("2.12 offline full status structure and IEEE bits", Queue212WireChecks.StatusLayout);
Test("2.12 offline queue boundaries preserve live refusal", Queue212WireChecks.Boundaries);
Test("2.12 signed16 purchase wire and live dispatch", Purchase212WireChecks.Run);
Test("2.12 MLS answers a purchase with the store result and full record", Purchase212WireChecks.LiveDenial);
Test("2.12 bootstrap profile binds catalogs and refuses legacy gameplay inputs", Bootstrap212Checks.Run);
Test("2.12 character profile binds skill and Training catalogs and fails closed", Character212Checks.Profile);
Test("2.12 skill trees: parent, prerequisite and level rules, ordinals to 159, respec keeps the starter", Character212Checks.TreePurchasesAndRespec);
Test("2.12 MLS rewards Training once and answers tree purchases with the 1793 record", Character212Checks.TrainingAndPurchaseOverMls);
Test("In-match character records go out in each MLS session's own protocol (0x0267 for 2.12, 0x024F for v1.0)", MlsRecordProtocolChecks.PushedRecordUsesSessionProtocol);
Test("2.12 character record 0x0267 is the v1.0 body plus exactly 256 tail bits", MlsRecordProtocolChecks.RecordTailIsV1BodyPlus256Bits);
Test("2.12 character profile startup applies Training level and respec floor/cap", Character212Checks.StartupWiring);
Test("2.12 character profile grants every UnlockTable product item to every character on read", Character212Checks.EntitledItems);
Test("2.12 Supply Depot codec: s16 item requests, record-on-success replies, 0x027C pair always sent", Economy212Checks.Codec);
Test("2.12 everything-owned switch grants every depot and pack item per faction and fails closed", Economy212Checks.Profile);
Test("2.12 MLS answers every depot request: success with the owning record, or an explicit failure", Economy212Checks.Session);
Test("2.12 everything-owned startup wiring and reset", Economy212Checks.StartupWiring);
Test("2.12 portal tickets preserve required authentication", Profile212Checks.PortalTickets);
Test("2.12 MAPS character creation and MAS login sessions", Profile212Checks.Sessions);
Test("2.12 profile IDs and strict selection", Profile212Checks.WireIds);
Test("MagAllowedFactions gives one faction mask for matchmaking and the MAPS hello", FactionAvailabilityChecks.Mask);
Test("MAPS hello offers only allowed factions at character creation (2.12 0x0038, v1.0 unchanged when unset)", FactionAvailabilityChecks.HelloMask);
Test("Character creation for a faction the world does not serve is refused with Error (1)", FactionAvailabilityChecks.CreateRefusal);
Test("2.12 character slot create and record layouts", Profile212Checks.CharacterLayouts);

Test("2.12 patch request vector and strict boundaries", Patch212Checks.Request);
Test("2.12 patch completion split settings and terminal bit", Patch212Checks.Completion);

Test("Medius removes an expired channel once, not on every tick", ChannelRemovalChecks.RemovedOnce);
Test("Medius channel removal schedule lets each removal through once", ChannelRemovalChecks.Schedule);
Test("configured world registry validation and placement", ConfiguredRegistryChecks.Run);
Test("configured registry simultaneous worlds and transfer", RegistryCoordinationChecks.Run);
if (!string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable(RealRegistryWorkerChecks.BinaryVariable)))
{
    Test("configured registry real workers", RealRegistryWorkerChecks.Run);
    Test("configured registry real workers grouped", RealRegistryWorkerChecks.RunParties);
    Test("configured registry real workers restart adoption", RealRegistryWorkerChecks.RunRestart);
    Test("configured registry real workers large world", RealRegistryWorkerChecks.RunLargeWorld);
    Test("configured registry real workers outlive a Medius restart", RealRegistryWorkerChecks.RunMediusRestart);
}
Test("registry DME host world and lease isolation", RegistryDmeHostChecks.Run);
Test("voice diagnostics are off by default, sample bounded and find lab voice blocks", VoiceDiagnosticsChecks.Run);
Test("voice relay is off by default and serves every static tier unless MAG_VOICE_RELAY_TIER=squad", VoiceRelayChecks.Options);
Test("voice_groups frames parse strictly into a relay table", VoiceRelayChecks.Codec);
Test("voice relay decisions by role, tier, side, binding, budget and proximity", VoiceRelayChecks.Decisions);
Test("voice relay uses the 2.12 group numbering for 1793 worlds and keeps v1.0 unchanged", VoiceRelayChecks.Numbering212);
Test("voice_groups are requested on the world stream only when asked", VoiceRelayChecks.Subscription);
Test("voice group sends parse by their address block, any group number", VoiceForwardingChecks.Parsing);
Test("the voice listener form carries the talker index and the library message; a removed form switch is ignored", VoiceForwardingChecks.ListenerForms);
Test("voice routing end to end by tier, side, proximity, mute and budget", VoiceForwardingChecks.Routing);
Test("voice relay host delivers group sends to bound listeners only", LeadershipProgressionChecks.VoiceRelayHost);
Test("squad requests are on by default and handed over without the voice relay", SquadRequestChecks.Options);
Test("squad requests measured from a 2.12 client reach the squad byte for byte", SquadRequestChecks.Measured);
Test("squad requests parse by wrapper, message number, exact size and byte order", SquadRequestChecks.Parsing);
Test("squad request decisions by match, squad, side, sender, value and rate", SquadRequestChecks.Decisions);
Test("group sends that are neither voice nor squad requests are counted by number and size", SquadRequestChecks.OtherSends);
Test("squad request host delivers to the sender's squad only and logs each request", LeadershipProgressionChecks.SquadRequestHost);
Test("voice sanctions are stored per account, expire, journal and refuse what they must", LeadershipProgressionChecks.VoiceSanctionStore);
Test("voice sanction cache refreshes on change, checks expiry per lookup and survives a bad read", LeadershipProgressionChecks.VoiceSanctionCacheRefresh);
Test("voice sanctions through mag-admin and the admin API: dry run, apply, list and refusals", LeadershipProgressionChecks.VoiceSanctionAdmin);
Test("DME port capacity configuration and leases", DmePortCapacityChecks.Budget);
Test("DME UDP advertised base translates only the client-visible port", DmePortCapacityChecks.AdvertisedBase);
Test("DME UDP advertised base reaches the DME from local worlds and the registry", DmePortCapacityChecks.AdvertisedBaseStartPaths);
Test("DME UDP source refusals are counted and logged at a limited rate", UdpSourceChecks.Counting);
Test("DME UDP refuses a changed source, a stranger, a replay and flapping, and keeps the bound one", UdpSourceChecks.ChangedSource);
Test("DME UDP move for good needs a silent known source and one lasting new port", UdpSourceChecks.Moved);
Test("DME ends a moved client's session like a disconnect and the account can rejoin at once", LeadershipProgressionChecks.MovedUdpSessionEnds);
Test("DME keeps a session with forged packets, on the results screen or with the switch off", LeadershipProgressionChecks.MovedUdpSessionKept);
Test("DME ends a moved client's session through the local worlds and the registry", LeadershipProgressionChecks.MovedUdpSessionOwners);
Test("DME moved-session switch is on unless 0", LeadershipProgressionChecks.MovedUdpSessionSwitch);
Test("DME port capacity bounds placement and keeps parties whole", DmePortCapacityChecks.Placement);
Test("DME port capacity refuses standalone admission and frees ports on release", DmePortCapacityChecks.Admission);
Test("DME port capacity holds registry players until transports release", DmePortCapacityChecks.Registry);
Test("DME port capacity admits a party as a unit or refuses it", DmePortCapacityChecks.Parties);
Test("configured registry restarted worker adoption", RegistryAdoptionChecks.Run);
Test("worker drain notices and subscription options parse strictly", WorkerDrainChecks.Codec);
Test("configured registry subscription options and worker drain notices", WorkerDrainChecks.Run);
Test("worker drain ends when a legacy world's worker is replaced, not on a reconnect", WorkerDrainChecks.ReplacedWorker);
Test("worker drain ends after a refused resume and a second restart", WorkerDrainChecks.ReplacedTwice);
Test("worker drain ends with an older worker, and capabilities are read again", WorkerDrainChecks.OtherCapabilities);
Test("worker drain keeps waiting players for the next worker", WorkerDrainChecks.WaitingPlayers);
Test("worker drain refusal before its notice keeps the player waiting", WorkerDrainChecks.RefusedBeforeNotice);
Test("worker drain or crash during an admission keeps its players waiting", WorkerDrainChecks.DuringAdmission);
Test("worker drain during an admission retry keeps the player waiting", WorkerDrainChecks.DuringRetry);
Test("a stream lost during an admission does not shut the match to other players", WorkerDrainChecks.SameWorkerDuringAdmission);
Test("a silently replaced worker keeps its players waiting", WorkerDrainChecks.SilentReplacement);
Test("a silently replaced worker ends a stream resume", WorkerDrainChecks.SilentReplacementInAGap);
Test("a silently replaced worker ends a stream resume that is already under way", WorkerDrainChecks.SilentReplacementInAReconnect);
Test("a worker that forgot the formation keeps its players waiting", WorkerDrainChecks.ForgottenFormation);
Test("worker drain ends with its incarnation in the registry and the operator's drain stays", WorkerDrainChecks.RegistryReplacedWorker);
Test("bundled server NEWS formatting and bounds", ServerNewsChecks.Formatting);
Test("bundled server NEWS and EULA wire responses", ServerNewsChecks.Run);
// The loader fixture must configure its synthetic input before a default MAPS
// session first initializes the immutable, process-wide bundled NEWS value.
// The production JSON committer requires Linux directory fsync; no bypass.
if (OperatingSystem.IsLinux())
    Test("2.12 TCP MAPS close and fresh MAS create login relogin", MapsMasTransportChecks.Run);

Test("active Armory loadout refresh", ActiveLoadoutRefreshChecks.Run);
Test("typed worker match profile bridge", MatchProfileBridgeChecks.Run);
Test("Interdiction native queue mask and status serialization", LeadershipProgressionChecks.InterdictionWireBoundary);
Test("Interdiction opt-in settings, two-faction profile and bot readiness", LeadershipProgressionChecks.InterdictionSettingsAndProfile);
Test("Interdiction one human reaches the configured bot-filled local world", LeadershipProgressionChecks.InterdictionOneHumanAdmission);
Test("2.12 main world serves partial faction pairs within MagAllowedFactions; v1.0 still needs every pair", LeadershipProgressionChecks.MainWorldPartialFactionPairs);
Test("2.12 main world forms Sabotage on the oldest queued faction and a queued attacker", LeadershipProgressionChecks.MainWorldSelectsByOldestQueuedFaction);
Test("local-world intent claim wins against a blocked replacement", LeadershipProgressionChecks.LocalWorldClaimWinsAgainstBlockedReplacement);
Test("local-world intent prunes disconnected and refused sessions", LeadershipProgressionChecks.LocalWorldPrunesDisconnectedAndRejectedIntents);
Test("local-world intent stale insertion preserves the replacement ticket", LeadershipProgressionChecks.LocalWorldStaleInsertionCannotReplaceCurrentTicket);
Test("local-world intent exhausted direct fallback fails without claiming a requeue", LeadershipProgressionChecks.LocalWorldUnansweredDirectJoinFailsWithoutRequeue);
Test("local-world intent preserves claimed humans across mode changes", LeadershipProgressionChecks.LocalWorldPreservesClaimedHuman);
Test("local-world intent fences a queued admission's late acknowledgement", LeadershipProgressionChecks.LocalWorldSwitchFencesQueuedAcknowledgement);
Test("local-world intent replaces another mode across sessions", LeadershipProgressionChecks.LocalWorldIntentReplacesOtherModes);
Test("local-world intent fences cancellation and replacement during direct allocation", LeadershipProgressionChecks.LocalWorldDirectAllocationIsFenced);
Test("local-world intent rejects allocations missing shared manager registration", LeadershipProgressionChecks.LocalWorldRejectsUnregisteredAllocation);
Test("Domination development solo bot-filled formation", LeadershipProgressionChecks.DominationSoloBotFill);
Test("Domination development solo settings", LeadershipProgressionChecks.DominationSoloSettings);
Test("2.12 development profile pin settings", LeadershipProgressionChecks.DevelopmentProfilePinSettings);
Test("2.12 development profile pin selection", LeadershipProgressionChecks.DevelopmentProfilePinSelection);
Test("2.12 development profile pin on a world and from a file", LeadershipProgressionChecks.DevelopmentProfilePinHost);
Test("2.12 map repeat history and switch", LeadershipProgressionChecks.MapRepeatHistory);
Test("2.12 map repeat map identity", LeadershipProgressionChecks.MapRepeatMapIdentity);
Test("2.12 map repeat avoided in every mode", LeadershipProgressionChecks.MapRepeatSelection);
Test("2.12 map repeat yields to waiting humans, pins and seats", LeadershipProgressionChecks.MapRepeatLimits);
Test("2.12 map repeat across worlds and late joins", LeadershipProgressionChecks.MapRepeatWorlds);
Test("2.12 extra local world settings and status merge", LeadershipProgressionChecks.LocalWorldSettings);
Test("2.12 local worlds route joins by mode and refuse unserved factions at once", LeadershipProgressionChecks.LocalWorldRouting);
Test("2.12 Escalation world variables, per-faction minima and status rows", LeadershipProgressionChecks.EscalationWorldSettings);
Test("2.12 Escalation joins (mask 0x2) reach their own world; kind 2 and other worlds refuse", LeadershipProgressionChecks.EscalationWorldRouting);
Test("2.12 Acquisition world settings, defaults and status merge", LeadershipProgressionChecks.AcquisitionWorldSettings);
Test("2.12 Acquisition needs one human and no per-side minimum; Domination keeps one per side", LeadershipProgressionChecks.AcquisitionPerTeamMinimum);
Test("2.12 Acquisition joins (mask 0x4) route to the Acquisition world only when configured", LeadershipProgressionChecks.AcquisitionWorldRouting);
Test("2.12 Multiqueue chooses one served, allowed and owned mode", LeadershipProgressionChecks.MultiqueueChoice);
Test("2.12 Multiqueue follows the DLC join guard and refuses with the most useful code", LeadershipProgressionChecks.MultiqueueOwnership);
Test("2.12 Multiqueue queues, cancels and late-joins on local worlds", LeadershipProgressionChecks.MultiqueueWorlds);
Test("2.12 queue controls are 86 exact bytes with a row per mode and faction", LeadershipProgressionChecks.QueueControlsWire);
Test("2.12 queue controls close only what the server never serves", LeadershipProgressionChecks.QueueControlsOpen);
Test("2.12 queue controls are sent at sign-in, once more, and on a settled change", LeadershipProgressionChecks.QueueControlsTiming);
Test("2.12 queue controls switch and lab lever", LeadershipProgressionChecks.QueueControlsSettings);
Test("world capacity codec gates rows above 64 on world_capacity_v1", WorldCapacityChecks.Codec);
Test("world capacity matchmaking caps humans per side and per world", WorldCapacityChecks.Matchmaking);
Test("world capacity grouped cohort masks at the human side bound", WorldCapacityChecks.GroupedCohortBound);
Test("world capacity placement, late join and late parties use human caps", WorldCapacityChecks.Placement);
Test("world capacity registry rows and host options", WorldCapacityChecks.Registry);
Test("per-recipient reply budget codec bounds", ReplyBudgetChecks.Codec);
Test("per-recipient reply budget follows the worker hello", ReplyBudgetChecks.Bridge);
Test("gameplay worker identity fencing", GameplayWorkerIdentityChecks.Run);
Test("retail waiting and cancellation wire", QueueWireChecks.Run);
Test("retail compact party wire", PartyWireChecks.Run);
Test("retail party authenticated membership", PartyMembershipChecks.Run);
Test("retail party squad selection and fairness", PartyMembershipChecks.Matchmaking);
Test("retail party atomic registry placement", LeadershipProgressionChecks.PartyRegistryPlacement);
Test("faction matchmaking fairness and role selection", FactionMatchmakingChecks.Run);
Test("three-faction profile rows and selections decode and encode; two-faction rows unchanged", ThreeFactionChecks.Codec);
Test("three-team matches end in team_{n}_victory beside the two-team reasons", ThreeFactionChecks.TerminalReasons);
Test("three-faction matchmaking has no opponent draw and honours per-faction minima", ThreeFactionChecks.Matchmaking);
Test("configure_match names three team minima for a three-faction world only", ThreeFactionChecks.Configure);
Test("pending human queue ownership and cancellation", PendingHumanQueueChecks.Run);
Test("independent terminal cohort transport and requeue", LeadershipProgressionChecks.IndependentMatchCohortAdmission);
Test("reward owners do not fill a world after 4096 admissions", RewardOwnerChecks.ManyJoins);
Test("reward owners outlast late rewards", RewardOwnerChecks.LateRewards);
Test("reward owners of an abandoned release are forgotten", RewardOwnerChecks.AbandonedReleases);
Test("reward owners in a registry world with a party", RewardOwnerChecks.Registry);
Test("reward owners that are unknown hold up no other reward", RewardOwnerChecks.UnknownOwners);
Test("reward backlog drains without a pause between full lists", RewardDrainChecks.Backlog);
Test("reward backlog keeps the pause after a failure or without progress", RewardDrainChecks.Pauses);
Test("rewards refused for good hold up only their own character's match", RewardRefusalChecks.Never);
Test("rewards refused for now are stored later in their order", RewardRefusalChecks.NotNow);
Test("rewards refused by a store with an older worker hold up only their match", RewardRefusalChecks.OlderWorker);
Test("postgres: a stored receipt that cannot be read holds up only its match", RewardRefusalChecks.UnreadableReceipt);
Test("reward backlog drains past refused rewards", RewardRefusalChecks.Drain);
Test("a blocked character takes only its share of the worker's list", RewardRefusalChecks.SharedList);
Test("refused rewards are not tried at the speed of a backlog", RewardRefusalChecks.ManyBlocked);
Test("refused rewards that fill the worker's list are named", RewardRefusalChecks.FullList);
Test("faction cohort formation while previous results are connected", LeadershipProgressionChecks.IndependentFactionCohortFormation);
Test("mag-admin raises levels safely and honours live logins", AdminCliChecks.Run);
Test("admin API is off by default and validates its configuration", AdminApiChecks.Settings);
Test("admin API signs requests like the portal vectors", AdminApiChecks.Vectors);
Test("admin API authenticates requests and shares the mag-admin rules", AdminApiChecks.Run);
Test("admin kill replies parse strictly and admin_kill_v1 is read from a hello", AdminKillChecks.Codec);
Test("admin kill reaches only the owning world, refuses each case and needs admin_kill_v1", AdminKillChecks.Run);
Test("mag-admin character kill acts through the admin API", AdminKillChecks.Cli);
Test("admin API reports DME ports in use against the cap", AdminApiChecks.DmePorts);
Test("metrics are off by default and validate their address", MetricsChecks.Settings);
Test("metrics text escapes labels and fills cumulative buckets", MetricsChecks.Totals);
Test("metrics status gauges come from the server status", MetricsChecks.Status);
Test("metrics name each extra local world", MetricsChecks.ExtraWorldNames);
Test("metrics endpoint serves only GET /metrics", MetricsChecks.Endpoint);
Test("metrics round trips time each server echo once", MetricsChecks.RoundTrips);
Test("server status world states and match counts", ServerStatusChecks.Describe);
Test("server status effective human limit within the DME port cap", ServerStatusChecks.HumanLimit);
Test("server status versions from the bundled changelogs", ServerStatusChecks.Versions);
Test("server status endpoint is signed, read-only and names no account", ServerStatusChecks.Endpoint);
Test("server status of a configured registry", ServerStatusChecks.Registry);
Test("medius starts through Program.Main, not the admin CLI", MediusEntryPointChecks.Run);
Test("operator starting level creates earned-equivalent characters", StartingLevelChecks.Run);
Test("operator Training level raises new completions to an earned-equivalent minimum", TrainingLevelChecks.Run);
Test("unsupported join requests name their rejection", JoinRejectionChecks.Run);
Test("refused gameplay admission names its release reason", AdmissionFailureChecks.Run);
Test("rejected gameplay release cannot hold admission forever", RejectedReleaseChecks.Run);
Test("gameplay admission policy configuration", LeadershipProgressionChecks.AdmissionPolicyConfiguration);
Test("unanswered gameplay admission is released and retried", LeadershipProgressionChecks.UnansweredAdmissionIsRetried);
Test("undelivered gameplay admission is sent again", LeadershipProgressionChecks.UndeliveredAdmissionIsResent);
Test("unanswered gameplay admission requeues or fails, never hangs", LeadershipProgressionChecks.UnansweredAdmissionRequeuesOrFails);
Test("restarted legacy gameplay worker is reconfigured before admission", LeadershipProgressionChecks.LegacyWorkerRestartReconfigures);
Test("gameplay bridge deadlines outlast short worker stalls", BridgeDeadlineChecks.Run);
Test("gameplay bridge finds the end of each reply", BridgeFramingChecks.Run);
Test("world stream resumes on the same worker and releases on a restart", LeadershipProgressionChecks.WorldStreamResumeKeepsPlayers);
Test("world stream that breaks again after every resume releases its players", () => LeadershipProgressionChecks.WorldStreamThatKeepsBreakingReleases(framesBeforeFailure: 0));
Test("world stream that breaks again a few frames after every resume releases its players", () => LeadershipProgressionChecks.WorldStreamThatKeepsBreakingReleases(framesBeforeFailure: 5));
Test("world stream breaks apart from each other keep their players", LeadershipProgressionChecks.SeparateWorldStreamBreaksKeepPlayers);

Test("committed loadout selection persistence", LoadoutSelectionChecks.Run);

Test("optional finishing and revive reward catalog fields", ReviveRewardChecks.Run);
Test("FRAGO kill reward bridge schema", LeadershipProgressionChecks.FragoBridgeSchema);
Test("settled reward ledger compaction keeps open matches", LeadershipProgressionChecks.RewardLedgerCompaction);
Test("settled reward ledger evicts retained rows only at the hard bound", LeadershipProgressionChecks.RewardLedgerHardBound);
Test("open matches overflowing the store give a clear reason", LeadershipProgressionChecks.RewardLedgerOpenOverflow);
Test("abandoned open match rows expire after the TTL and compact", LeadershipProgressionChecks.RewardLedgerAbandonedRowExpiry);
Test("late rewards for abandoned match rows are credited once", LeadershipProgressionChecks.RewardLedgerLateRewardForAbandonedRow);
Test("open match row TTL setting", LeadershipProgressionChecks.RewardLedgerOpenRowTtlSetting);
Test("undated rows of ended matches are dated by any reward and expire", LeadershipProgressionChecks.RewardLedgerUndatedRowExpiry);
Test("FRAGO authored coefficient validation", LeadershipProgressionChecks.FragoCatalogValidation);
Test("FRAGO admission omits the field for older gameplay workers", LeadershipProgressionChecks.FragoOlderWorkerAdmission);
Test("FRAGO admission capability and zero award", LeadershipProgressionChecks.FragoAdmissionCapability);
Test("FRAGO durable XP and match points settlement", LeadershipProgressionChecks.FragoDurableSettlement);
Test("FRAGO failed commit, overflow and malformed receipt", LeadershipProgressionChecks.FragoFailedCommitAndOverflow);
Test("FRAGO support reward bridge schema", LeadershipProgressionChecks.FragoActionBridgeSchema);
Test("FRAGO support admission compatibility", LeadershipProgressionChecks.FragoActionAdmissionCapability);
Test("FRAGO support durable XP and match points settlement", LeadershipProgressionChecks.FragoActionDurableSettlement);
Test("repair reward catalog and bridge schema", LeadershipProgressionChecks.RepairRewardSchema);
Test("repair reward admission compatibility", LeadershipProgressionChecks.RepairRewardAdmissionCompatibility);
Test("repair reward durable XP and match points settlement", LeadershipProgressionChecks.RepairRewardDurableSettlement);
Test("assist reward admission compatibility", LeadershipProgressionChecks.AssistRewardAdmission);
Test("assist reward durable XP and match points settlement", LeadershipProgressionChecks.AssistRewardDurableSettlement);
Test("objective FRAGO bridge receipt schema", LeadershipProgressionChecks.ObjectiveFragoBridgeSchema);
Test("objective FRAGO admission compatibility", LeadershipProgressionChecks.ObjectiveFragoAdmissionCapability);
Test("objective FRAGO admission opt-in survives reservation release", LeadershipProgressionChecks.ObjectiveFragoAdmissionRetainedOnRelease);
Test("objective FRAGO durable XP and match points settlement", LeadershipProgressionChecks.ObjectiveFragoDurableSettlement);
Test("objective FRAGO overflow and invalid direct settlement", LeadershipProgressionChecks.ObjectiveFragoOverflowAndInvalidContext);
Test("extended objective admission compatibility", LeadershipProgressionChecks.ExtendedObjectiveAdmissionCapability);
Test("extended objective bridge receipt schema", LeadershipProgressionChecks.ExtendedObjectiveBridgeSchema);
Test("extended objective optional catalog group validation", LeadershipProgressionChecks.ExtendedObjectiveCatalogValidation);
Test("extended objective independent admission and released owner", LeadershipProgressionChecks.ExtendedObjectiveAdmissionRetained);
Test("extended objective durable XP and match points settlement", LeadershipProgressionChecks.ExtendedObjectiveDurableSettlement);
Test("leadership terminal reward bridge schema", LeadershipProgressionChecks.BridgeSchema);
Test("leadership authored creation and ordinary XP promotion", LeadershipProgressionChecks.CreationAndExperience);
Test("leadership optional authored table validation", LeadershipProgressionChecks.CatalogValidation);
Test("leadership terminal award retention and compatibility floor", LeadershipProgressionChecks.DurableSettlement);
Test("leadership final context requires an authored catalog", LeadershipProgressionChecks.MissingCatalogRetry);
Test("leadership admission capability follows the catalog", LeadershipProgressionChecks.AdmissionCapability);
Test("leadership reconnect admission serializes reward settlement", LeadershipProgressionChecks.AdmissionRewardRace);
Test("2.12 admission sends the current character record; v1.0 admission sends none", LeadershipProgressionChecks.AdmissionRecord212);
Test("leadership commit failure, retry, and overflow", LeadershipProgressionChecks.FailedCommit);
Test("leadership nomination preference wire", LeadershipProgressionChecks.NominationPreferenceWire);
Test("leadership nomination preference reaches admission", LeadershipProgressionChecks.NominationPreferenceAdmission);
Test("leadership nomination preference on legacy rows and pending sessions", LeadershipProgressionChecks.NominationPreferenceLegacyAndUnbound);
Test("selected kit ownership and complete store preservation", LoadoutPreferenceStoreChecks.Run);
Test("postgres character store matches the JSON store operation for operation", LeadershipProgressionChecks.PostgresMatchesJsonStore);
Test("postgres 2.12 career purge audit", LeadershipProgressionChecks.CareerPurgeAudit);
Test("postgres 2.12 career read timeout and recovery", LeadershipProgressionChecks.CareerReadTimeout);
Test("postgres 2.12 career isolation and XP breaker", LeadershipProgressionChecks.CareerIsolation);
Test("postgres 2.12 career statistics replay, compatible migration and export", LeadershipProgressionChecks.PostgresCareerStatistics);
Test("postgres character store migrations refuse altered and newer schemas", LeadershipProgressionChecks.PostgresMigrations);
Test("postgres character store commits concurrent rewards and creations exactly once", LeadershipProgressionChecks.PostgresConcurrentCommits);
Test("postgres character store outages surface as deferrable IO failures and fail fast", LeadershipProgressionChecks.PostgresOutageDefers);
Test("postgres reward ledger retention prunes rows with their receipts and keeps history", LeadershipProgressionChecks.PostgresLedgerRetention);
Test("postgres character store imports, verifies and exports a JSON store", LeadershipProgressionChecks.PostgresImportVerifyExport);
Test("postgres character store export keeps history to the JSON bound and verifies what it wrote", LeadershipProgressionChecks.PostgresExportBeyondJsonBound);
Test("postgres character store connections from a secret directory use TLS without GSSAPI", LeadershipProgressionChecks.PostgresSecretDirectoryConnection);
Test("postgres character store import is idempotent with a dry run, counts and digests", LeadershipProgressionChecks.PostgresImportCommandLine);
Test("postgres voice sanctions match the JSON store, journal, import, export and migrate", LeadershipProgressionChecks.PostgresVoiceSanctions);
Test("postgres character slots match the JSON store, refuse what it refuses and serialize creations", LeadershipProgressionChecks.PostgresCharacterSlots);
Test("postgres character slots upgrade a schema-2 database in place", LeadershipProgressionChecks.PostgresCharacterSlotUpgrade);
Test("postgres voice writes answer at once while the synchronous standby stalls; a cut-off commit is an unknown outcome", LeadershipProgressionChecks.PostgresVoiceWritesIgnoreStalledStandby);
Test("retail saved loadout delete commits and compacts the owned layout", LoadoutPreferenceStoreChecks.DeleteThroughMls);
Test("retail skill purchase owns its equipment for loadout saves", LoadoutPreferenceStoreChecks.RetailSkillPurchaseOwnsItsEquipment);
Test("character slots: three per account, soft deletion with the name moved aside, restore and purge", LeadershipProgressionChecks.CharacterSlotStore);
Test("character slots through MAPS and MAS: three allowed, slot positions, delete requests and login", LeadershipProgressionChecks.CharacterSlotSessions);
Test("character delete keeps the MAS session: keepalives answered, re-create and login on the same channel", LeadershipProgressionChecks.CharacterDeleteKeepsMasSession);
Test("character slots through mag-admin and the admin API: per-character targets, restore and purge", LeadershipProgressionChecks.CharacterSlotAdmin);
Test("skill respec wire: bare 0254 request, 0255 failure bit or record", LeadershipProgressionChecks.RespecWire);
Test("respec point floor setting parses whole points and fails fast", LeadershipProgressionChecks.RespecFloorSetting);
Test("respec point floor applies on load to every slot, keeps higher balances and is inert unset", LeadershipProgressionChecks.RespecFloorOnLoad);
Test("skill respec refunds, rebuilds kits, spends the fee and the floor tops it up", LeadershipProgressionChecks.RespecSpendAndTopUp);
Test("skill respec refusals change nothing and answer a bare failure", LeadershipProgressionChecks.RespecRefusals);
Test("respec points per slot in mag-admin and the admin API", LeadershipProgressionChecks.RespecAdminView);
Test("postgres skill respec stores the count and balance and floors on read", LeadershipProgressionChecks.PostgresRespec);
Test("respec fee cap setting, charged fee and the count the client is sent", LeadershipProgressionChecks.RespecFeeCapSetting);
Test("respec fee cap: ten respecs in a row each cost and show 3000; unset fees rise", LeadershipProgressionChecks.RespecFeeCapRepeats);
Test("account-bound NP identity creation and persistence", NpIdentityChecks.Run);
Test("MLS answers lobby player-card character data for any character", LeadershipProgressionChecks.PlayerCardLookup);
Test("retail player online and game-info wire", LeadershipProgressionChecks.PlayerStatusWire);
Test("MLS answers a friend card's online and game-info queries and the invite reaches them", LeadershipProgressionChecks.FriendCardStatus);
Test("retail account logout wire", LeadershipProgressionChecks.AccountLogoutWire);
Test("MLS acknowledges the launcher logout and keeps the next login", LeadershipProgressionChecks.AccountLogoutKeepsNextLogin);
Test("retail MLS replies carry a non-zero plugin id the client echoes", LeadershipProgressionChecks.MlsPluginId);
Test("retail MLS answers the clan list, invitations and lobby-entry clan requests", LeadershipProgressionChecks.RetailClanList);
Test("linked characters display their online ID, not the stored login key", LeadershipProgressionChecks.PlayerCardDisplayName);
Test("gameplay admission carries the display name", LeadershipProgressionChecks.PlayerCardAdmissionName);
Test("portal ticket vectors from the portal", PortalTicketChecks.Vectors);
Test("portal ticket layout, key, time and identity rules", PortalTicketChecks.Rules);
Test("portal ticket chunk reassembly", PortalTicketChecks.Reassembly);
Test("portal ticket nonce use limit", PortalTicketChecks.Replay);
Test("portal ticket one live session per account", PortalTicketChecks.LiveSessions);
Test("portal ticket environment configuration", PortalTicketChecks.Configuration);
Test("portal ticket MAS and MAPS sign-in, off mode unchanged", PortalTicketChecks.Sessions);
Test("unanswered plugin payload logs redact credentials and long unknown bodies", PayloadLogChecks.Run);

Test("bounded retail mode capacities", () =>
{
    Check(LocalDmeHost.SupportedMaximumPlayers(20231, 1) == 64, "Retail Acquisition bound");
    Check(LocalDmeHost.SupportedMaximumPlayers(20231, 0) == 64, "Retail Sabotage bound");
    Check(LocalDmeHost.SupportedMaximumPlayers(20231, 3) == 64, "Retail Suppression bound");
    Check(LocalDmeHost.SupportedMaximumPlayers(20231, 2) == 8, "Legacy Domination bound");
    Check(LocalDmeHost.SupportedMaximumPlayers(20231, 2, hasDominationProfiles: true) == 64, "Profile-backed Domination bound");
    Check(LocalDmeHost.SupportedMaximumPlayers(20230, 2, hasDominationProfiles: true) == 8, "Prototype Domination bound");
    Check(LocalDmeHost.SupportedMaximumPlayers(20230, 3) == 8, "Prototype bound");
    Throws<ArgumentException>(() => LocalDmeHost.SupportedMaximumPlayers(20230, 1));
    Throws<ArgumentException>(() => LocalDmeHost.SupportedMaximumPlayers(20230, 0));
    Check(LocalDmeHost.SupportedMaximumPlayers(20231, 4) == 64, "Retail Escalation bound");
    Throws<ArgumentException>(() => LocalDmeHost.SupportedMaximumPlayers(20230, 4));
    Check(LocalDmeHost.SupportedMaximumPlayers(20231, 5) == 64, "Retail Interdiction human bound");
});

Test("startup team minima share bridge policy and advertised total", () =>
{
    var policy = new MagMatchStartupPolicy(1, 8, new[] { 2, 1 });
    Check(policy.MinimumPlayers == 3, "Status must not advertise fewer players than team minima");
    using var request = System.Text.Json.JsonDocument.Parse(System.Text.Json.JsonSerializer.Serialize(policy.ConfigureRequest("synthetic", 20231)));
    var root = request.RootElement;
    Check(root.GetProperty("minimum_players").GetInt32() == 3 && root.GetProperty("maximum_players").GetInt32() == 8, "Bridge aggregate differs from status");
    Check(root.GetProperty("minimum_players_per_team").EnumerateArray().Select(x => x.GetInt32()).SequenceEqual(new[] {2,1}), "Bridge team minima");
    var bounded = policy.WithProfileMaximum(4);
    using var boundedRequest = System.Text.Json.JsonDocument.Parse(System.Text.Json.JsonSerializer.Serialize(bounded.ConfigureRequest("synthetic", 20231)));
    Check(boundedRequest.RootElement.GetProperty("maximum_players").GetInt32() == 4 &&
        boundedRequest.RootElement.GetProperty("minimum_players").GetInt32() == 3 &&
        boundedRequest.RootElement.GetProperty("minimum_players_per_team").EnumerateArray().Select(x => x.GetInt32()).SequenceEqual(new[] { 2, 1 }),
        "Profile maximum must bound bridge configuration while preserving minima");
    Check(policy.WithProfileMaximum(64).MaximumPlayers == 8, "Profile must preserve a lower operator limit");
    Throws<ArgumentException>(() => policy.WithProfileMaximum(2));
    Check(new MagMatchStartupPolicy(5,8,null).MinimumPlayers == 5, "Legacy total minimum");
    Check(new MagMatchStartupPolicy(1,8,null).MinimumPlayers == 1, "Solo default");
    var supplied = new[] {1,1};
    var copied = new MagMatchStartupPolicy(1,8,supplied); supplied[0]=8;
    Check(copied.MinimumPlayers == 2, "Policy changed with caller array");
    foreach (var teams in new[] {new[] {1}, new[] {1,1,1,1}, new[] {-1,1}, new[] {-1,1,1}, new[] {5,4}, new[] {int.MaxValue,1}})
        Throws<ArgumentException>(() => new MagMatchStartupPolicy(1,8,teams));
    Throws<ArgumentException>(() => new MagMatchStartupPolicy(0,8,null));
    Throws<ArgumentException>(() => new MagMatchStartupPolicy(9,8,null));
});

Test("signed skill fields and strict request length", () =>
{
    foreach (sbyte id in new sbyte[] { -1, 0, 1, 126, 127 })
    {
        var bytes = MagMessageCodec.Serialize(new MagPurchaseSkillRequest { SkillId = id });
        // Independent field check: two big-endian type bytes, then signed ID.
        Check(bytes.Length == 3 && bytes[0] == 2 && bytes[1] == 80 && bytes[2] == unchecked((byte)id), "Skill wire layout");
        Check(MagMessageCodec.TryParseClient(bytes, out var parsed) && parsed is MagPurchaseSkillRequest request && request.SkillId == id, "Signed ID");
        Check(!MagMessageCodec.TryParseClient(bytes[..^1], out _), "Truncation accepted");
        Check(!MagMessageCodec.TryParseClient(bytes.Concat(new byte[1]).ToArray(), out _), "Trailing byte accepted");
    }
});

Test("application-specific item widths and malformed loadouts", () =>
{
    foreach (int appId in new[] { 20230, 20231 })
    {
        var kit = new MagLoadout { UpdateId = 2 };
        short maximum = (short)(appId == 20230 ? 1023 : 4095);
        kit.Items[0] = 1;
        kit.Items[21] = maximum;
        var bytes = MagMessageCodec.SerializeForApplication(new MagLoadoutUpdateRequest { LoadoutIndex = 4, Loadout = kit }, appId);
        Check(MagMessageCodec.TryParseClientForApplication(bytes, appId, out var parsed) && parsed is MagLoadoutUpdateRequest request &&
            request.LoadoutIndex == 4 && request.Loadout.UpdateId == 2 && request.Loadout.Items.SequenceEqual(kit.Items), "Loadout fields");
        Check(!MagMessageCodec.TryParseClientForApplication(bytes[..^1], appId, out _), "Truncated loadout");
        var badIndex = (byte[])bytes.Clone(); badIndex[2] = 5;
        Check(!MagMessageCodec.TryParseClientForApplication(badIndex, appId, out _), "Invalid loadout index");
        kit.Items[0] = (short)(maximum + 1);
        Throws<ArgumentException>(() => MagMessageCodec.SerializeForApplication(new MagLoadoutUpdateRequest { Loadout = kit }, appId));
    }
    Throws<ArgumentException>(() => MagMessageCodec.Serialize(new MagLoadoutUpdateRequest { Loadout = new MagLoadout { Items = new short[21] } }));
});

Test("response direction, unaligned boolean and zero padding", () =>
{
    foreach (bool success in new[] { false, true })
    {
        var bytes = MagMessageCodec.Serialize(new MagLoadoutUpdateResponse { Success = success });
        Check(bytes.Length == 3 && bytes[0] == 2 && bytes[1] == 32 && bytes[2] == (success ? 128 : 0), "Response bit layout");
        Check(MagMessageCodec.TryParse(bytes, out var parsed) && parsed is MagLoadoutUpdateResponse response && response.Success == success, "Response bit");
        Check(!MagMessageCodec.TryParseClient(bytes, out _), "Server response admitted as request");
        bytes[^1] |= 1;
        Check(!MagMessageCodec.TryParse(bytes, out _), "Nonzero padding accepted");
    }
});

Test("retail saved loadout delete wire and profile bounds", () =>
{
    byte[] request = { 0x02, 0x21, 4 };
    Check(MagMessageCodec.TryParseClientForApplication(request, 20231, out var parsed) &&
        parsed is MagRetailLoadoutDeleteRequest { LoadoutIndex: 4 } &&
        MagMessageCodec.SerializeForApplication(parsed, 20231).SequenceEqual(request), "Retail delete index wire differs");
    Check(!MagMessageCodec.TryParseClientForApplication(request, 20230, out _) &&
        !MagMessageCodec.TryParseClientForApplication(request[..^1], 20231, out _) &&
        !MagMessageCodec.TryParseClientForApplication(new byte[] { 2, 0x21, 5 }, 20231, out _) &&
        !MagMessageCodec.TryParseClientForApplication(new byte[] { 2, 0x21, 0, 0 }, 20231, out _), "Wrong profile or malformed delete index admitted");
    Throws<ArgumentException>(() => MagMessageCodec.SerializeForApplication(parsed, 20230));
    foreach (bool success in new[] { false, true })
    {
        byte[] response = { 0x02, 0x22, (byte)(success ? 0x80 : 0) };
        Check(MagMessageCodec.TryParseForApplication(response, 20231, out parsed) &&
            parsed is MagRetailLoadoutDeleteResponse result && result.Success == success &&
            MagMessageCodec.SerializeForApplication(result, 20231).SequenceEqual(response), "Retail delete result bit differs");
        Check(!MagMessageCodec.TryParseClientForApplication(response, 20231, out _) &&
            !MagMessageCodec.TryParseForApplication(response, 20230, out _), "Wrong retail delete result direction or profile admitted");
        response[2] |= 1;
        Check(!MagMessageCodec.TryParseForApplication(response, 20231, out _), "Delete response accepted nonzero padding");
    }
});

Test("full synthetic record preserves fields in each profile", () =>
{
    foreach (int appId in new[] { 20230, 20231 })
    {
        var record = new MagCharacterRecord { Name = "Example", AccountId = 7, Faction = 1, SkillPoints = 9, VeteranLevel = 2, Flags = 1 };
        record.AvailableItems[23] = 3;
        record.Skills[4] = 5;
        record.NpId[35] = 1;
        var bytes = MagMessageCodec.SerializeForApplication(new MagPurchaseSkillResponse { Success = true, Record = record }, appId);
        Check(MagMessageCodec.TryParseForApplication(bytes, appId, out var parsed) && parsed is MagPurchaseSkillResponse, "Record parse");
        var actual = ((MagPurchaseSkillResponse)parsed).Record;
        Check(actual.Name == "Example" && actual.AccountId == 7 && actual.SkillPoints == 9 && actual.AvailableItems[23] == 3 && actual.Skills[4] == 5 && actual.NpId[35] == 1, "Record fields");
        Check(appId != 20231 || (actual.VeteranLevel == 2 && actual.Flags == 1), "Retail tail");
        Check(!MagMessageCodec.TryParseForApplication(bytes[..^1], appId, out _), "Truncated record");
    }
});

Test("external synthetic catalog validates assignments and clones defaults", () =>
{
    var directory = Path.Combine(Path.GetTempPath(), "mag-synthetic-" + Guid.NewGuid());
    Directory.CreateDirectory(directory);
    try
    {
        string itemsPath = Path.Combine(directory, "items.json"), defaultsPath = Path.Combine(directory, "defaults.json");
        File.WriteAllText(itemsPath, """
            {"source":"synthetic example; not game data","schema_version":1,"application_id":20230,
             "definitions":{"weapons":{"Example":{"parameters":{"magazine_capacity":1}}}},
             "items":{"1":{"item_id":1,"name":"Example","item_type":"kWeapon","definition":{"group":"weapons","name":"Example"}}}}
            """);
        var slots = Enumerable.Repeat((short)-1, 22).ToArray(); slots[0] = 1;
        File.WriteAllText(defaultsPath, System.Text.Json.JsonSerializer.Serialize(new {
            source = "synthetic example; not game data", application_id = 20230,
            factions = new[] { new { faction = 0, loadouts = new[] { new { update_id = 2, items = slots } } } }
        }));
        var catalog = MagLoadoutCatalog.Load(itemsPath, defaultsPath);
        var defaults = catalog.DefaultsForFaction(0);
        Check(defaults.Length == 5 && catalog.HasValidPrimary(defaults[0]), "External catalog");
        defaults[0].Items[0] = 2;
        Check(!catalog.Valid(defaults[0]), "Unknown assignment admitted");
        Check(catalog.DefaultsForFaction(0)[0].Items[0] == 1, "Catalog state exposed");
        Throws<FileNotFoundException>(() => MagLoadoutCatalog.Load(Path.Combine(directory, "missing.json"), defaultsPath));
    }
    finally { Directory.Delete(directory, true); }
});

Test("development RSA key consistency and unchanged external JSON schema", () =>
{
    var key = DevelopmentRsaKeys.ForProcess;
    Check(ReferenceEquals(key, new Server.Medius.Config.ServerSettings().DefaultKey), "Per-process key changed");
    Check(key.N.BitLength == 512 && key.E.Equals(BigInteger.ValueOf(17)), "Legacy modulus/exponent width");
    var value = BigInteger.ValueOf(42);
    Check(value.ModPow(key.E, key.N).ModPow(key.D, key.N).Equals(value), "RSA pair inconsistent");
    var json = JsonConvert.SerializeObject(key);
    var copy = JsonConvert.DeserializeObject<RsaKeyPair>(json);
    Check(copy.N.Equals(key.N) && copy.E.Equals(key.E) && copy.D.Equals(key.D), "External n/e/d schema");
});

Test("ticket-login credential seeds are not shared", () =>
{
    var first = new MediusTicketLoginRequest();
    var second = new MediusTicketLoginRequest();
    Check(first.Password.Length == 32 && second.Password.Length == 32 && first.Password != second.Password, "Shared credential seed");
});

Test("PS3 hello requires external templates and never modifies caller bytes", () =>
{
    var names = new[] { "HORIZON_SCERT_MAS_CERTIFICATE_PATH", "HORIZON_SCERT_MLS_CERTIFICATE_PATH" };
    var previous = names.Select(Environment.GetEnvironmentVariable).ToArray();
    try
    {
        foreach (var name in names) Environment.SetEnvironmentVariable(name, null);
        using var output = new MemoryStream();
        using var writer = new MessageWriter(output) { MediusVersion = 112 };
        Throws<InvalidOperationException>(() => new RT_MSG_SERVER_HELLO().Serialize(writer));
        Throws<InvalidOperationException>(() => new RT_MSG_SERVER_HELLO { MLS = true }.Serialize(writer));
        Throws<InvalidDataException>(() => new RT_MSG_SERVER_HELLO { Certificate = new byte[1] }.Serialize(writer));
        var synthetic = new byte[0x1d4];
        var hello = new RT_MSG_SERVER_HELLO { Certificate = synthetic, RsaPublicKey = BigInteger.ValueOf(42) };
        output.SetLength(0); output.Position = 0;
        hello.Serialize(writer);
        Check(output.Length == synthetic.Length && output.ToArray()[0x194] == 42, "MAS modulus placement");
        Check(synthetic.All(value => value == 0), "Template was modified");
    }
    finally { for (int i = 0; i < names.Length; i++) Environment.SetEnvironmentVariable(names[i], previous[i]); }
});

Test("aggregate grouping retains strict boundary and singleton behavior", () =>
{
    var groups = new[] { 2, 3, 1, 9, 1 }.GroupWhileAggregating(0, (sum, item) => sum + item, (sum, item) => sum < 6)
        .Select(group => group.ToArray()).ToArray();
    Check(groups.Length == 4 && groups[0].SequenceEqual(new[] { 2, 3 }) && groups[1].SequenceEqual(new[] { 1 }) &&
        groups[2].SequenceEqual(new[] { 9 }) && groups[3].SequenceEqual(new[] { 1 }), "Grouping boundary");
    Check(!Array.Empty<int>().GroupWhileAggregating(0, (sum, item) => sum + item, (sum, item) => true).Any(), "Empty grouping");
    int predicates = 0;
    var singleton = new[] { 99 }.GroupWhileAggregating(5, (sum, item) => sum + item, (sum, item) => { predicates++; return false; }).Single();
    Check(singleton.Single() == 99 && predicates == 0, "First item must not be rejected");
});

Test("BCL minimum selection keeps comparer, first tie and empty rejection", () =>
{
    Check(Utils.MinBy(new[] { "aa", "b", "c" }, value => value.Length, Comparer<int>.Default) == "b", "First minimum tie");
    Check(Utils.MinBy(new[] { 1, 3, 2 }, value => value, Comparer<int>.Create((a, b) => b.CompareTo(a))) == 3, "Custom comparer");
    Throws<InvalidOperationException>(() => Utils.MinBy(Array.Empty<string>(), value => value, null));
    Throws<ArgumentNullException>(() => Utils.MinBy<string, int>(null, value => value.Length, null));
});

Test("BCL timeout wrappers propagate completion, failure and cancellation", () =>
{
    Check(Task.FromResult(7).TimeoutAfter(TimeSpan.Zero).GetAwaiter().GetResult() == 7, "Completed result");
    Task.CompletedTask.TimeoutAfter(TimeSpan.Zero).GetAwaiter().GetResult();
    Throws<InvalidOperationException>(() => Task.FromException<int>(new InvalidOperationException()).TimeoutAfter(TimeSpan.FromSeconds(1)).GetAwaiter().GetResult());
    Throws<TaskCanceledException>(() => Task.FromCanceled(new CancellationToken(true)).TimeoutAfter(TimeSpan.FromSeconds(1)).GetAwaiter().GetResult());
    var pending = new TaskCompletionSource<int>();
    Throws<TimeoutException>(() => pending.Task.TimeoutAfter(TimeSpan.Zero).GetAwaiter().GetResult());
    Check(!pending.Task.IsCompleted, "Timeout canceled underlying work");
    Check(!pending.Task.TryAwait(TimeSpan.Zero).GetAwaiter().GetResult(), "Pending TryAwait");
    Check(Task.CompletedTask.TryAwait(TimeSpan.Zero).GetAwaiter().GetResult(), "Completed TryAwait");
    Throws<TimeoutException>(() => Task.FromException(new TimeoutException()).TryAwait(TimeSpan.FromSeconds(1)).GetAwaiter().GetResult());
});

Test("public address is explicit external configuration without network discovery", () =>
{
    const string variable = "HORIZON_PUBLIC_IP";
    var previous = Environment.GetEnvironmentVariable(variable);
    try
    {
        Environment.SetEnvironmentVariable(variable, null);
        Throws<InvalidOperationException>(() => Utils.GetPublicIPAddress());
        Environment.SetEnvironmentVariable(variable, "invalid");
        Throws<InvalidOperationException>(() => Utils.GetPublicIPAddress());
        Environment.SetEnvironmentVariable(variable, "203.0.113.7");
        Check(Utils.GetPublicIPAddress() == "203.0.113.7", "Configured public IPv4");
    }
    finally { Environment.SetEnvironmentVariable(variable, previous); }
});

Test("advertised endpoints validate independently from listener ports", () =>
{
    var defaults = MagNetworkSettings.Load(_ => null);
    Check(defaults.Address.ToString() == "127.0.0.1" && defaults.AuthPort == 10475 &&
        defaults.LobbyPort == 10478 && defaults.GameTcpPort == 10473, "Legacy defaults");
    var values = new Dictionary<string, string> { ["MAG_ADVERTISE_IPV4"] = "203.0.113.10",
        ["MAG_AUTH_DNS"] = "auth.example.invalid", ["MAG_AUTH_PORT"] = "11475",
        ["MAG_LOBBY_PORT"] = "11478", ["MAG_GAME_TCP_PORT"] = "11473" };
    string Read(string key) => values.GetValueOrDefault(key);
    var configured = MagNetworkSettings.Load(Read);
    Check(configured.Address.ToString() == "203.0.113.10" && configured.AuthDns == "auth.example.invalid" &&
        configured.AuthPort == 11475 && configured.LobbyPort == 11478 && configured.GameTcpPort == 11473, "External endpoints");
    var previous = values.Keys.ToDictionary(key => key, Environment.GetEnvironmentVariable);
    try
    {
        foreach (var pair in values) Environment.SetEnvironmentVariable(pair.Key, pair.Value);
        var response = new MagLoginRegistry().Issue(1, 1, DateTime.UtcNow).CreateResponse(1);
        Check(System.Text.Encoding.ASCII.GetString(response.ServerAddress).TrimEnd('\0') == "203.0.113.10" &&
            response.ServerPort == 11478, "Login response uses advertised endpoint");
    }
    finally
    { foreach (var pair in previous) Environment.SetEnvironmentVariable(pair.Key, pair.Value); }
    foreach (string bad in new[] { "0.0.0.0", "127.1", "::1", "256.1.2.3", "224.1.2.3", " 203.0.113.10" })
    { values["MAG_ADVERTISE_IPV4"] = bad; Throws<ArgumentException>(() => MagNetworkSettings.Load(Read)); }
    values["MAG_ADVERTISE_IPV4"] = "203.0.113.10";
    foreach (string bad in new[] { "0", "65536", "-1", " 10475" })
    { values["MAG_AUTH_PORT"] = bad; Throws<ArgumentException>(() => MagNetworkSettings.Load(Read)); }
    values["MAG_AUTH_PORT"] = "10475";
    foreach (string bad in new[] { "", "https://auth.example.invalid/", "auth.example.invalid/path" })
    { values["MAG_AUTH_DNS"] = bad; Throws<ArgumentException>(() => MagNetworkSettings.Load(Read)); }
});

Console.WriteLine($"{passed} synthetic checks passed.");
