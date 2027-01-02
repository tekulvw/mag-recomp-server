using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using RT.Models;
namespace Server.Medius {
 public sealed class GameplayBridgeMessage {
  public string ReservationId {get;}
  public uint WorldId {get;}
  public ushort PlayerId {get;}
  public byte PluginId {get;}
  public byte[] Payload {get;}
  internal GameplayBridgeMessage(string reservationId,uint worldId,ushort playerId,byte pluginId,byte[] payload) {
   ReservationId=reservationId;WorldId=worldId;PlayerId=playerId;PluginId=pluginId;Payload=payload;
  }
  public RT_MSG_SERVER_PLUGIN_TO_APP ToScertMessage()=>new RT_MSG_SERVER_PLUGIN_TO_APP{PluginId=PluginId,Payload=Payload};
 }
 public sealed class GameplayReward {
  public string RewardId {get;}
  public string MatchId {get;}
  public string ReservationId {get;}
  public uint WorldId {get;}
  public ushort PlayerId {get;}
  public string AccountId {get;}
  public uint CharacterId {get;}
  public string Kind {get;}
  public uint Units {get;}
  public GameplayLeadershipResult Leadership {get;}
  public bool? Frago {get;}
  public GameplayStatistics Statistics {get; internal init;}
  internal GameplayReward(string id,string reservation,string match,uint world,ushort player,string account,uint character,string kind,uint units,GameplayLeadershipResult leadership,bool? frago) {
   RewardId=id;ReservationId=reservation;MatchId=match;WorldId=world;PlayerId=player;AccountId=account;CharacterId=character;Kind=kind;Units=units;
   Leadership=leadership;Frago=frago;
  }
 }
 public sealed class GameplayLoadoutSelection {
  public string SelectionId {get;}
  public string ReservationId {get;}
  public uint WorldId {get;}
  public ushort PlayerId {get;}
  public string AccountId {get;}
  public uint CharacterId {get;}
  public ulong Revision {get;}
  public byte InventoryIndex {get;}
  public ulong LayoutRevision {get;}
  internal GameplayLoadoutSelection(string id,string reservation,uint world,ushort player,string account,uint character,ulong revision,byte index,ulong layoutRevision) {
   SelectionId=id;ReservationId=reservation;WorldId=world;PlayerId=player;AccountId=account;CharacterId=character;Revision=revision;InventoryIndex=index;LayoutRevision=layoutRevision;
  }
  public bool MatchesOwner(string reservation,uint world,ushort player,string account,uint character)=>
   string.Equals(ReservationId,reservation,StringComparison.Ordinal)&&WorldId==world&&PlayerId==player&&
   string.Equals(AccountId,account,StringComparison.Ordinal)&&CharacterId==character;
  internal bool Same(GameplayLoadoutSelection other)=>other!=null&&SelectionId==other.SelectionId&&ReservationId==other.ReservationId&&WorldId==other.WorldId&&PlayerId==other.PlayerId&&AccountId==other.AccountId&&CharacterId==other.CharacterId&&Revision==other.Revision&&InventoryIndex==other.InventoryIndex&&LayoutRevision==other.LayoutRevision;
 }
 public enum GameplayBridgeFailure { None, Timeout, Unavailable, InvalidRequest, MalformedResponse, WorkerIdentityMismatch }
 public sealed class GameplayMatchTerminal {
  public uint WorldId {get;}
  public string MatchId {get;}
  public string Reason {get;}
  public IReadOnlyList<string> ReservationIds {get;}
  internal GameplayMatchTerminal(uint world,string match,string reason,IReadOnlyList<string> reservations) { WorldId=world;MatchId=match;Reason=reason;ReservationIds=reservations; }
  /// <summary>A two-team match ends in <c>attacker_victory</c> or <c>defender_victory</c>; a three-team
  /// (Escalation) match in <c>team_{n}_victory</c>, n the winning team (level slot) 0..2.</summary>
  public static bool KnownReason(string reason)=>reason is "attacker_victory" or "defender_victory" or
   "team_0_victory" or "team_1_victory" or "team_2_victory";
 }
 /// <summary>An applied admin_kill: <c>killed</c>, <c>gave_up</c> or <c>refused</c> (with the planner's denial code).</summary>
 public sealed record GameplayAdminKillOutcome(string Result, string Reason);
 /// <summary>A served world frame's place in its worker process's numbered stream.</summary>
 public sealed record GameplayWorldStreamPosition(string Epoch, ulong Sequence);
 public sealed record GameplayPartyReservation(string Status, string FormationId, string ProfileId, string CohortId,
  uint WorldId, ulong AdmissionEpoch, byte? Team, ushort? Squad, IReadOnlyList<string> ReservationIds);
 public sealed class GameplayBridgeResponse {
  public bool Ok {get;}
  public string Error {get;}
  public GameplayBridgeFailure Failure {get;}
  public long ElapsedMilliseconds {get; internal set;}
  public bool IsTransientFailure => Failure == GameplayBridgeFailure.Timeout || Failure == GameplayBridgeFailure.Unavailable;
  /// <summary>The bridge failed before it began writing the request: the name did not resolve
  /// or no connection opened in time. The worker cannot have seen it, so it is safe to send
  /// again over a new connection. False for every reply and for any later failure.</summary>
  public bool RequestNotSent {get; internal set;}
  public IReadOnlyList<GameplayBridgeMessage> Messages {get;}
  public IReadOnlyList<GameplayReward> Rewards {get;}
  public bool MoreStatistics {get; internal set;}
  public GameplayMatchTerminal MatchTerminal {get;}
  public IReadOnlyList<GameplayLoadoutSelection> LoadoutSelections {get;}
  public IReadOnlyList<string> Capabilities {get;}
  public IReadOnlyList<MagMatchProfile> MatchProfiles {get;}
  public GameplaySelectedMatch SelectedMatch {get;}
  public GameplayWorkerIdentity WorkerIdentity {get;}
  public GameplayPartyReservation PartyReservation {get;}
  public bool SupportsPartyReservations => Capabilities.Contains("party_reservation_v1",StringComparer.Ordinal);
  public bool SupportsPartyLateEntry => SupportsPartyReservations && Capabilities.Contains("party_late_entry_v1",StringComparer.Ordinal);
  public bool SupportsActiveLoadoutRefresh => Capabilities.Contains("active_loadout_refresh_v1",StringComparer.Ordinal);
  public bool SupportsCommittedLoadoutSelections => Capabilities.Contains("committed_loadout_selection_v1",StringComparer.Ordinal);
  public bool SupportsLoadoutLayoutChanges => Capabilities.Contains("loadout_layout_revision_v1",StringComparer.Ordinal);
  public bool SupportsWorkerRegistry => Capabilities.Contains("worker_registry_v1",StringComparer.Ordinal);
  public bool SupportsBotFill => Capabilities.Contains("bot_fill_v1",StringComparer.Ordinal);
  public bool SupportsWorldStreamResume => Capabilities.Contains("world_stream_resume_v1",StringComparer.Ordinal);
  public bool SupportsEventReplay => Capabilities.Contains("event_replay_v1",StringComparer.Ordinal);
  public bool SupportsWorldCapacity => Capabilities.Contains(MagWorldCapacity.Capability,StringComparer.Ordinal);
  public bool SupportsPerRecipientReplyBudget => Capabilities.Contains(GameplayReplyLimits.PerRecipientCapability,StringComparer.Ordinal);
  public GameplayWorldStreamPosition WorldStream {get; internal set;}
  /// <summary>A world frame's relay table (voice_groups_v1), sent only to a subscriber that asked.</summary>
  public Server.Dme.VoiceGroupsFrame VoiceGroups {get; internal set;}
  public bool SupportsVoiceGroups => Capabilities.Contains(Server.Dme.VoiceRelayOptions.Capability,StringComparer.Ordinal);
  /// <summary>The worker releases what a previous Horizon process admitted when another one subscribes.</summary>
  public bool SupportsControlPlaneRebind => Capabilities.Contains(ControlPlaneRebindCapability,StringComparer.Ordinal);
  public const string ControlPlaneRebindCapability="control_plane_rebind_v1";
  /// <summary>The worker announces a shutdown drain on world frames to a subscriber that asks.</summary>
  public bool SupportsWorkerDrain => Capabilities.Contains(WorkerDrainCapability,StringComparer.Ordinal);
  public const string WorkerDrainCapability="worker_drain_v1";
  /// <summary>A world frame from a worker that is shutting down and admits no one (worker_drain_v1).</summary>
  public bool WorkerDraining {get; internal set;}
  /// <summary>The worker runs an operator kill as the player's own KillSelf (admin_kill_v1).</summary>
  public bool SupportsAdminKill => Capabilities.Contains(AdminKillCapability,StringComparer.Ordinal);
  public const string AdminKillCapability="admin_kill_v1";
  /// <summary>What an applied admin_kill did, only in its own reply.</summary>
  public GameplayAdminKillOutcome AdminKill {get; internal set;}
  internal GameplayBridgeResponse(bool ok,string error,IReadOnlyList<GameplayBridgeMessage> messages,GameplayBridgeFailure failure=GameplayBridgeFailure.None,IReadOnlyList<GameplayReward> rewards=null,GameplayMatchTerminal matchTerminal=null,IReadOnlyList<GameplayLoadoutSelection> loadoutSelections=null,IReadOnlyList<string> capabilities=null,IReadOnlyList<MagMatchProfile> matchProfiles=null,GameplaySelectedMatch selectedMatch=null,GameplayWorkerIdentity workerIdentity=null,GameplayPartyReservation partyReservation=null){PartyReservation=partyReservation;MatchProfiles=matchProfiles??Array.Empty<MagMatchProfile>();SelectedMatch=selectedMatch;WorkerIdentity=workerIdentity;LoadoutSelections=loadoutSelections??Array.Empty<GameplayLoadoutSelection>();Capabilities=capabilities??Array.Empty<string>();Ok=ok;Error=error;Messages=messages;Failure=failure;Rewards=rewards??Array.Empty<GameplayReward>();MatchTerminal=matchTerminal;}
  internal static GameplayBridgeResponse Failed(GameplayBridgeFailure failure,long elapsed)=>new GameplayBridgeResponse(false,null,Array.Empty<GameplayBridgeMessage>(),failure){ElapsedMilliseconds=elapsed};
 }
 /// <summary>Bounds on one gameplay reply. <see cref="Legacy"/> is shared by every recipient. A worker
 /// that advertises <see cref="PerRecipientCapability"/> in its hello gives each recipient its own
 /// allowance of shared frames, so its replies may use <see cref="PerRecipient"/>.</summary>
 public sealed record GameplayReplyLimits(int Messages,int PayloadBytes,int ResponseBytes) {
  public const string PerRecipientCapability="reply_budget_per_recipient_v1";
  public static readonly GameplayReplyLimits Legacy=new(128,24000,131072);
  // 32 recipients x 16 messages / 6,144 bytes, plus a direct reply; the hex
  // payload and per-message fields of 262,144 payload bytes stay below 1 MiB.
  public static readonly GameplayReplyLimits PerRecipient=new(1024,262144,1048576);
 }
 /// <summary>Strict bridge v2 reply codec. Event and release replies may carry bounded, independently addressed reliable messages.</summary>
 public static class GameplayBridgeResponseCodec {
  public const int MaximumMessageBytes=1397;
  public const int MaximumResponseBytes=131072;
  public const int MaximumMessages=128;
  static bool ExactFields(JsonElement value,params string[] expected) {
   if(value.ValueKind!=JsonValueKind.Object)return false;
   var names=new HashSet<string>(StringComparer.Ordinal);
   foreach(var property in value.EnumerateObject())if(!names.Add(property.Name)||!expected.Contains(property.Name))return false;
   return names.Count==expected.Length;
  }
  static bool Identifier(string value)=>value!=null&&value.Length>=16&&value.Length<=64&&value.All(c=>c>='a'&&c<='z'||c>='A'&&c<='Z'||c>='0'&&c<='9'||c=='-'||c=='_');
  static bool TryParseLeadership(JsonElement value, out GameplayLeadershipResult leadership) {
   leadership=null;
   if(!ExactFields(value,"role","baseline")||!value.GetProperty("role").TryGetByte(out var role))return false;
   var baseline=value.GetProperty("baseline");
   if(!ExactFields(baseline,"leadership_level","nominations","matches_since_last_command")||
    !baseline.GetProperty("leadership_level").TryGetByte(out var level)||!baseline.GetProperty("nominations").TryGetByte(out var nominations)||
    !baseline.GetProperty("matches_since_last_command").TryGetByte(out var recency))return false;
   leadership=new GameplayLeadershipResult(role,new GameplayLeadershipBaseline(level,nominations,recency));
   return leadership.IsValid;
  }
  static bool TryParseAdminKill(JsonElement value,out GameplayAdminKillOutcome outcome) {
   outcome=null;
   bool hasReason=value.ValueKind==JsonValueKind.Object&&value.TryGetProperty("reason",out _);
   if(!ExactFields(value,hasReason?new[]{"result","reason"}:new[]{"result"})||value.GetProperty("result").ValueKind!=JsonValueKind.String)return false;
   string result=value.GetProperty("result").GetString();
   string reason=null;
   if(hasReason) {
    var field=value.GetProperty("reason");
    if(field.ValueKind!=JsonValueKind.String)return false;
    reason=field.GetString();
    if(reason.Length==0||reason.Length>64||!reason.All(c=>char.IsAsciiLetterOrDigit(c)||c=='_'||c=='-'))return false;
   }
   // Only a refusal names a reason.
   if(result is not ("killed" or "gave_up" or "refused")||(result=="refused")!=(reason!=null))return false;
   outcome=new GameplayAdminKillOutcome(result,reason);
   return true;
  }
  public static bool TryParse(byte[] line,string requestId,bool eventReply,out GameplayBridgeResponse response)=>
   TryParse(line,requestId,eventReply,GameplayReplyLimits.Legacy,out response);
  public static bool TryParse(byte[] line,string requestId,bool eventReply,GameplayReplyLimits limits,out GameplayBridgeResponse response) {
   response=null;if(line==null||limits==null||line.Length>limits.ResponseBytes||string.IsNullOrEmpty(requestId))return false;
   try {
    using var document=JsonDocument.Parse(line);var root=document.RootElement;
    bool hasRewards=root.TryGetProperty("rewards",out var rewards);
    bool moreStatistics=root.TryGetProperty("more_statistics",out var more);
    bool hasTerminal=root.TryGetProperty("match_terminal",out var terminal);
    bool hasSelections=root.TryGetProperty("loadout_selections",out var selections);
    bool hasCapabilities=root.TryGetProperty("capabilities",out var capabilities);
    bool hasProfiles=root.TryGetProperty("match_profiles",out var profiles);
    bool hasSelectedMatch=root.TryGetProperty("selected_match",out var selectedMatch);
    bool hasWorkerIdentity=root.TryGetProperty("worker_identity",out var workerIdentity);
    bool hasParty=root.TryGetProperty("party_reservation",out var party);
    bool hasWorldStream=root.TryGetProperty("world_stream",out var worldStream);
    bool hasVoiceGroups=root.TryGetProperty("voice_groups",out var voiceGroups);
    bool hasDraining=root.TryGetProperty("worker_draining",out var draining);
    bool hasAdminKill=root.TryGetProperty("admin_kill",out var adminKill);
    var fields=new List<string>{"v","request_id","ok","error","messages"};if(hasParty)fields.Add("party_reservation");if(hasProfiles)fields.Add("match_profiles");if(hasSelectedMatch)fields.Add("selected_match");if(hasSelections)fields.Add("loadout_selections");if(hasCapabilities)fields.Add("capabilities");if(hasRewards)fields.Add("rewards");if(hasTerminal)fields.Add("match_terminal");if(hasWorkerIdentity)fields.Add("worker_identity");if(hasWorldStream)fields.Add("world_stream");if(hasVoiceGroups)fields.Add("voice_groups");if(hasDraining)fields.Add("worker_draining");if(hasAdminKill)fields.Add("admin_kill");
    if(moreStatistics)fields.Add("more_statistics");
    if(!ExactFields(root,fields.ToArray())||!root.GetProperty("v").TryGetInt32(out var version)||version!=2||
     root.GetProperty("request_id").ValueKind!=JsonValueKind.String||root.GetProperty("request_id").GetString()!=requestId)return false;
    GameplayWorkerIdentity parsedIdentity=null;
    if(hasWorkerIdentity) {
     if(!ExactFields(workerIdentity,"worker_id","incarnation_id"))return false;
     var workerId=workerIdentity.GetProperty("worker_id").GetString();
     var incarnationId=workerIdentity.GetProperty("incarnation_id").GetString();
     if(!GameplayWorkerIdentity.IsValidIdentifier(workerId)||!GameplayWorkerIdentity.IsValidIdentifier(incarnationId))return false;
     parsedIdentity=new GameplayWorkerIdentity(workerId,incarnationId);
    }
    var ok=root.GetProperty("ok");if(ok.ValueKind!=JsonValueKind.True&&ok.ValueKind!=JsonValueKind.False)return false;
    var error=root.GetProperty("error");if(error.ValueKind!=JsonValueKind.Null&&error.ValueKind!=JsonValueKind.String)return false;
    bool success=ok.GetBoolean();if(success&&error.ValueKind!=JsonValueKind.Null)return false;
    var messages=root.GetProperty("messages");if(messages.ValueKind!=JsonValueKind.Array||messages.GetArrayLength()>limits.Messages||
     ((!success||!eventReply)&&messages.GetArrayLength()!=0))return false;
    var parsed=new List<GameplayBridgeMessage>();int totalBytes=0;
    foreach(var message in messages.EnumerateArray()) {
     if(!ExactFields(message,"reservation_id","world_id","player_id","plugin_id","payload_hex"))return false;
     var reservation=message.GetProperty("reservation_id");var hex=message.GetProperty("payload_hex");
     if(reservation.ValueKind!=JsonValueKind.String||!Identifier(reservation.GetString())||hex.ValueKind!=JsonValueKind.String||
      !message.GetProperty("world_id").TryGetUInt32(out var world)||!message.GetProperty("player_id").TryGetUInt16(out var player)||
      !message.GetProperty("plugin_id").TryGetByte(out var plugin)||plugin!=1)return false;
     string text=hex.GetString();if(text.Length==0||text.Length>MaximumMessageBytes*2||text.Length%2!=0)return false;
     totalBytes+=text.Length/2;if(totalBytes>limits.PayloadBytes)return false;
     parsed.Add(new GameplayBridgeMessage(reservation.GetString(),world,player,plugin,Convert.FromHexString(text)));
    }
    var parsedRewards=new List<GameplayReward>();var rewardIds=new HashSet<string>(StringComparer.Ordinal);
    if(hasRewards) {
     if(rewards.ValueKind!=JsonValueKind.Array||rewards.GetArrayLength()>32||(!success&&rewards.GetArrayLength()!=0))return false;
     foreach(var reward in rewards.EnumerateArray()) {
      bool hasLeadership=reward.TryGetProperty("leadership",out var leadershipContext);
      bool hasFrago=reward.TryGetProperty("frago",out var fragoContext);
      var rewardFields=new List<string>{"reward_id","reservation_id","match_id","world_id","player_id","account_id","character_id","kind","units"};
      bool hasStats=reward.TryGetProperty("statistics",out var stats);
      if(hasStats)rewardFields.Add("statistics");
      if(hasLeadership)rewardFields.Add("leadership");
      if(hasFrago)rewardFields.Add("frago");
      if(!ExactFields(reward,rewardFields.ToArray()))return false;
      string id=reward.GetProperty("reward_id").GetString(),reservation=reward.GetProperty("reservation_id").GetString(),match=reward.GetProperty("match_id").GetString(),account=reward.GetProperty("account_id").GetString(),kind=reward.GetProperty("kind").GetString();
      if(id==null||id.Length<1||id.Length>128||!id.All(c=>char.IsAsciiLetterOrDigit(c)||c=='-'||c=='_')||!rewardIds.Add(id)||!Identifier(reservation)||!Identifier(match)||!MagDevelopmentAccountPolicy.ValidAccount(account)||
       !reward.GetProperty("world_id").TryGetUInt32(out var world)||!reward.GetProperty("player_id").TryGetUInt16(out var player)||!reward.GetProperty("character_id").TryGetUInt32(out var character)||character==0||
       !reward.GetProperty("units").TryGetUInt32(out var units)|| units>int.MaxValue) return false;
      GameplayStatistics sheet=null;
      if(hasStats) {
       bool hasWeapons=stats.ValueKind==JsonValueKind.Object&&stats.TryGetProperty("weapons",out _);
       if(kind!="career_statistics"||units!=1||hasFrago||hasLeadership||
        !(hasWeapons?ExactFields(stats,"mode","values","weapons"):ExactFields(stats,"mode","values"))||
        !stats.GetProperty("mode").TryGetByte(out byte mode)||stats.GetProperty("values").ValueKind!=JsonValueKind.Object)return false;
       sheet=new GameplayStatistics(mode,new());
       foreach(var p in stats.GetProperty("values").EnumerateObject())
        if(!byte.TryParse(p.Name,out byte stat)||stat.ToString()!=p.Name||!p.Value.TryGetInt32(out int n)||!sheet.Values.TryAdd(stat,n))return false;
       if(hasWeapons) {
        var weapons=stats.GetProperty("weapons");
        if(weapons.ValueKind!=JsonValueKind.Object)return false;
        sheet=sheet with { Weapons=new() };
        foreach(var p in weapons.EnumerateObject()) {
         if(!ushort.TryParse(p.Name,out ushort item)||item.ToString()!=p.Name||p.Value.ValueKind!=JsonValueKind.Array||p.Value.GetArrayLength()!=3)return false;
         var triple=new int[3];
         for(int i=0;i<3;i++)if(!p.Value[i].TryGetInt32(out triple[i]))return false;
         if(!sheet.Weapons.TryAdd(item,triple))return false;
        }
       }
       if(!sheet.Valid)return false;
      } else if(!MagProgressionCatalog.ValidKindUnits(kind,(int)units))return false;
      GameplayLeadershipResult leadership=null;
      if(hasLeadership&&(!MagProgressionCatalog.IsFinalRewardKind(kind)||!TryParseLeadership(leadershipContext,out leadership)))return false;
      if(hasFrago&&(fragoContext.ValueKind!=JsonValueKind.True||!MagProgressionCatalog.ValidFragoContext(kind,(int)units,true)))return false;
      parsedRewards.Add(new GameplayReward(id,reservation,match,world,player,account,character,kind,units,leadership,hasFrago?true:null){Statistics=sheet});
     }
    }
    if(moreStatistics&&(more.ValueKind!=JsonValueKind.True||!parsedRewards.Any(r=>r.Statistics!=null)))return false;
    var parsedCapabilities=new List<string>();var capabilityNames=new HashSet<string>(StringComparer.Ordinal);
    if(hasCapabilities) {
     if(capabilities.ValueKind!=JsonValueKind.Array||capabilities.GetArrayLength()>32)return false;
     foreach(var capability in capabilities.EnumerateArray()) {
      if(capability.ValueKind!=JsonValueKind.String)return false;
      var name=capability.GetString();if(name.Length==0||name.Length>64||!name.All(c=>char.IsAsciiLetterOrDigit(c)||c=='_'||c=='-')||!capabilityNames.Add(name))return false;
      parsedCapabilities.Add(name);
     }
    }
    var parsedSelections=new List<GameplayLoadoutSelection>();var selectionIds=new HashSet<string>(StringComparer.Ordinal);var selectionOwners=new HashSet<string>(StringComparer.Ordinal);
    if(hasSelections) {
     if(selections.ValueKind!=JsonValueKind.Array||selections.GetArrayLength()>32||(!success&&selections.GetArrayLength()!=0))return false;
     foreach(var selection in selections.EnumerateArray()) {
      string[] selectionFields={"selection_id","reservation_id","world_id","player_id","account_id","character_id","revision","inventory_index"};
      ulong layoutRevision=0;
      if(selection.TryGetProperty("layout_revision",out var layout)) {
       if(!layout.TryGetUInt64(out layoutRevision)||layoutRevision==0)return false;
       selectionFields=selectionFields.Append("layout_revision").ToArray();
      }
      if(!ExactFields(selection,selectionFields))return false;
      string id=selection.GetProperty("selection_id").GetString(),reservation=selection.GetProperty("reservation_id").GetString(),account=selection.GetProperty("account_id").GetString();
      if(id==null||id.Length==0||id.Length>128||!id.All(c=>char.IsAsciiLetterOrDigit(c)||c=='-'||c=='_')||!selectionIds.Add(id)||!Identifier(reservation)||!selectionOwners.Add(reservation)||!MagDevelopmentAccountPolicy.ValidAccount(account)||
       !selection.GetProperty("world_id").TryGetUInt32(out var world)||!selection.GetProperty("player_id").TryGetUInt16(out var player)||!selection.GetProperty("character_id").TryGetUInt32(out var character)||character==0||
       !selection.GetProperty("revision").TryGetUInt64(out var revision)||revision==0||!selection.GetProperty("inventory_index").TryGetByte(out var index)||index>=5)return false;
      parsedSelections.Add(new GameplayLoadoutSelection(id,reservation,world,player,account,character,revision,index,layoutRevision));
     }
    }
    GameplayMatchTerminal parsedTerminal=null;
    if(hasTerminal&&terminal.ValueKind!=JsonValueKind.Null) {
     if(!success||!eventReply||!ExactFields(terminal,"world_id","match_id","reason","reservation_ids")||
      !terminal.GetProperty("world_id").TryGetUInt32(out var world)||terminal.GetProperty("match_id").ValueKind!=JsonValueKind.String||
      !Identifier(terminal.GetProperty("match_id").GetString())||terminal.GetProperty("reason").ValueKind!=JsonValueKind.String)return false;
     var reason=terminal.GetProperty("reason").GetString();if(!GameplayMatchTerminal.KnownReason(reason))return false;
     var members=terminal.GetProperty("reservation_ids");if(members.ValueKind!=JsonValueKind.Array||members.GetArrayLength()>64)return false;
     var identities=new HashSet<string>(StringComparer.Ordinal);var ordered=new List<string>();
     foreach(var member in members.EnumerateArray()) {if(member.ValueKind!=JsonValueKind.String||!Identifier(member.GetString())||!identities.Add(member.GetString()))return false;ordered.Add(member.GetString());}
     parsedTerminal=new GameplayMatchTerminal(world,terminal.GetProperty("match_id").GetString(),reason,ordered.AsReadOnly());
    }
    IReadOnlyList<MagMatchProfile> parsedProfiles=Array.Empty<MagMatchProfile>();GameplaySelectedMatch parsedMatch=null;
    if(hasProfiles&&!GameplayMatchProfileCodec.Profiles(profiles,success,capabilityNames.Contains(MagWorldCapacity.Capability),
     capabilityNames.Contains(GameplayMatchProfileCodec.ThreeFactionCapability),out parsedProfiles))return false;
    // A select reply carries no capabilities; the host accepts a three-faction selection only for the
    // three-faction row it chose (GameplaySelectedMatch.Selects), which needed the capability.
    if(hasSelectedMatch&&!GameplayMatchProfileCodec.Selection(selectedMatch,success,true,out parsedMatch))return false;
    GameplayPartyReservation parsedParty=null;
    if(hasParty && party.ValueKind!=JsonValueKind.Null) {
     if(!success||eventReply||party.ValueKind!=JsonValueKind.Object)return false;
     var status=party.GetProperty("status").GetString();
     var keys=new[]{"status","formation_id","profile_id","cohort_id","world_id","admission_epoch","reservation_ids"};
     bool reserved=status=="reserved";
     if((!reserved&&status!="released")||!ExactFields(party,reserved ? keys.Concat(new[]{"team","squad"}).ToArray() : keys))return false;
     var formation=party.GetProperty("formation_id").GetString();
     var profile=party.GetProperty("profile_id").GetString();
     var cohort=party.GetProperty("cohort_id").GetString();
     if(!Identifier(formation)||!Identifier(cohort)||string.IsNullOrEmpty(profile)||profile.Length>64||
      !profile.All(c=>char.IsAsciiLetterOrDigit(c)||c=='-'||c=='_')||
      !party.GetProperty("world_id").TryGetUInt32(out var world)||
      !party.GetProperty("admission_epoch").TryGetUInt64(out var epoch)||epoch==0)return false;
     var members=party.GetProperty("reservation_ids");
     if(members.ValueKind!=JsonValueKind.Array||members.GetArrayLength()>32||(reserved&&members.GetArrayLength()<2))return false;
     var ids=new List<string>();
     foreach(var member in members.EnumerateArray()) {
      var id=member.GetString();
      if(!Identifier(id)||ids.Contains(id,StringComparer.Ordinal))return false;
      ids.Add(id);
     }
     byte? team=null; ushort? squad=null;
     if(reserved) {
      if(!party.GetProperty("team").TryGetByte(out var side)||side>1||!party.GetProperty("squad").TryGetUInt16(out var unit)||unit/16!=side)return false;
      team=side;squad=unit;
     }
     parsedParty=new GameplayPartyReservation(status,formation,profile,cohort,world,epoch,team,squad,ids.AsReadOnly());
    }
    GameplayWorldStreamPosition parsedPosition=null;
    if(hasWorldStream) {
     if(!success||!ExactFields(worldStream,"epoch","sequence")||worldStream.GetProperty("epoch").ValueKind!=JsonValueKind.String||
      !worldStream.GetProperty("sequence").TryGetUInt64(out var sequence))return false;
     var epoch=worldStream.GetProperty("epoch").GetString();
     if(epoch.Length<16||epoch.Length>64||!epoch.All(c=>char.IsAsciiLetterOrDigit(c)||c=='-'||c=='_'))return false;
     parsedPosition=new GameplayWorldStreamPosition(epoch,sequence);
    }
    Server.Dme.VoiceGroupsFrame parsedVoiceGroups=null;
    if(hasVoiceGroups&&(!success||!GameplayVoiceGroupsCodec.TryParse(voiceGroups,out parsedVoiceGroups)))return false;
    // Only ever sent as true, and only on a successful frame.
    if(hasDraining&&(!success||draining.ValueKind!=JsonValueKind.True))return false;
    GameplayAdminKillOutcome parsedAdminKill=null;
    if(hasAdminKill&&(!success||!eventReply||!TryParseAdminKill(adminKill,out parsedAdminKill)))return false;
    response=new GameplayBridgeResponse(success,error.ValueKind==JsonValueKind.String?error.GetString():null,parsed.AsReadOnly(),rewards:parsedRewards.AsReadOnly(),matchTerminal:parsedTerminal,loadoutSelections:parsedSelections.AsReadOnly(),capabilities:parsedCapabilities.AsReadOnly(),matchProfiles:parsedProfiles,selectedMatch:parsedMatch,workerIdentity:parsedIdentity,partyReservation:parsedParty){MoreStatistics=moreStatistics,WorldStream=parsedPosition,VoiceGroups=parsedVoiceGroups,WorkerDraining=hasDraining,AdminKill=parsedAdminKill};return true;
   }catch(Exception e)when(e is JsonException||e is InvalidOperationException||e is FormatException||e is ArgumentException||e is KeyNotFoundException){return false;}
  }
 }
}
