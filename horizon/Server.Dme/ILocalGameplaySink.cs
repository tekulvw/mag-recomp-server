using RT.Models; using Server.Dme.Models;
namespace Server.Dme {
 // Explicit opt-in extension. Null preserves the stock DME path.
 public interface ILocalGameplaySink {
  bool TryBind(ClientObject client, RT_MSG_CLIENT_CONNECT_TCP_AUX_UDP connect);
  bool CanUse(ClientObject client);
  void Connected(ClientObject client);
  void Event(ClientObject client,string transport,byte rtType,byte? pluginId,byte[] payload);
  // A group-addressed send that GroupSend.IsHandled accepts: voice, a squad request or another message.
  void Voice(ClientObject client,string transport,byte rtType,byte[] body);
  // The client's UDP moved to another port for good (UdpSourceDrops.HasMoved). Ends its match session
  // like a disconnect and returns true, or returns false when it is not in a running match.
  bool EndMovedSession(ClientObject client);
 }
}
