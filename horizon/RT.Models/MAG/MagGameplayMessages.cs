using System;
namespace RT.Models.MAG {
 public sealed class MagGamePluginGreeting : MagMessage { public override ushort MessageType => 0x0010; }
 /// <summary>Retail NetMessageTypePluginId (original mage_g.elf 0x15B360): retail inserted KeepAlive at 0x0003, so the prototype 0x0010 greeting is 0x0011.</summary>
 public sealed class MagRetailGamePluginGreeting : MagMessage { public override ushort MessageType => 0x0011; }
 public class MagJoinGameRequest : MagPluginClientMessage {
  public override ushort MessageType => 0x0011;
  public byte Preference {get;set;} public uint Value {get;set;} public byte ClientType {get;set;}
 }
 public class MagJoinGameResponse : MagPluginClientMessage {
  public override ushort MessageType => 0x0012;
  /// <summary>The refusal a 2.12 session is sent instead of <see cref="Result"/> when that is not 0. Never
  /// written to a v1.0 session: only the 2.12 translation reads it. Null: the generic refusal.</summary>
  public MagJoinResult212? Result212 {get;set;}
  public byte Result {get;set;} public uint MediusWorldUid {get;set;}
  public ushort ConnectionType {get;set;} public ushort AddressType {get;set;}
  public byte[] ServerAddress {get;set;}=new byte[16]; public ushort ServerPort {get;set;}
  public uint WorldId {get;set;} public byte[] AccessKey {get;set;}=new byte[17]; public uint Piuid {get;set;}
 }
 public sealed class MagServerStatusRequest : MagPluginClientMessage { public override ushort MessageType => 0x024b; }
 public sealed class MagServerStatusResponse : MagPluginClientMessage {
  public override ushort MessageType => 0x024c;
  public uint[] PlayersInGame {get;set;}=new uint[12]; public uint[] ShadowWarScores {get;set;}=new uint[12];
  public byte[] ContractOwners {get;set;}=new byte[9]; public uint[] QueueSizes {get;set;}=new uint[12];
  public uint[] MinimumPlayers {get;set;}=new uint[4]; public bool[] QueueEnabled {get;set;}=new bool[12];
 }
}

namespace RT.Models.MAG {
 // Retail001E8C2C/0012D4B8: two preference words, client type and trailing party ID.
 public sealed class MagRetailJoinGameRequest : MagJoinGameRequest {
  public override ushort MessageType => 0x0012;
  // Value inherited from prototype is preference payload word0. Word1 semantics remain unproven.
  public uint Value1 {get;set;} public uint PartyId {get;set;}
 }
 /// <summary>The 2.12 client's own list of join results (0x0013). Not NetResult numbers, and not known to
 /// hold for v1.0. The text is what the player is shown; any other value shows the generic one.</summary>
 public enum MagJoinResult212 : byte {
  Joined = 0,
  /// <summary>"The requested game could not be joined."</summary>
  Failed = 2,
  /// <summary>"The queue for this game type has been disabled."</summary>
  QueueDisabled = 3,
  /// <summary>"This game does not support your faction."</summary>
  FactionNotSupported = 4,
  /// <summary>"The requested game cannot be found."</summary>
  NotFound = 5,
  /// <summary>"The requested game is full."</summary>
  Full = 6,
  /// <summary>"You do not have the downloadable content required to join this gametype."</summary>
  ContentRequired = 8
 }
 public sealed class MagRetailJoinGameResponse : MagJoinGameResponse { public override ushort MessageType => 0x0013; }
}
