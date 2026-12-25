using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using RT.Models;
using RT.Models.MAG;

namespace Server.Medius
{
    public sealed partial class MagMlsSession
    {
        // 1793 Supply Depot requests: 0x0275 purchase, 0x0277 refund and 0x027B assign wallet entry. The client
        // keeps only two pending replies with a 15 s timeout, so every well-formed request after Ready is answered.
        // With the 2.12 "everything owned" switch, every record already owns every depot item and shows the
        // switch's cash, so each request succeeds with the character's unchanged record: a purchase needs nothing,
        // a refund keeps the item, and an assignment leaves the (voucher) wallet empty. Without the switch there is
        // no economy: each request gets an explicit failure.
        private IReadOnlyList<RT_MSG_SERVER_PLUGIN_TO_APP> HandleEconomy212(byte[] payload, ushort type, DateTime now)
        {
            if (State != SessionState.Ready) { LastRefusal = "economy-before-ready"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
            ObserveActivity(now);
            bool assign = type == MagEconomy212Codec.AssignWalletRequestType;
            string detail; short itemId = 0;
            if (assign)
            {
                if (!MagEconomy212Codec.TryParseAssignWalletRequest(payload, ApplicationId, WireProtocolVersion, out int first, out int second))
                { LastRefusal = "malformed-assign-wallet"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                detail = $"wallet-assign/{first}/{second}";
            }
            else
            {
                if (!MagEconomy212Codec.TryParseItemRequest(payload, ApplicationId, WireProtocolVersion, out _, out itemId))
                { LastRefusal = "malformed-economy-item-request"; return Array.Empty<RT_MSG_SERVER_PLUGIN_TO_APP>(); }
                detail = (type == MagEconomy212Codec.PurchaseRequestType ? "economy-purchase" : "economy-refund") + "/item=" + itemId;
            }
            RT_MSG_SERVER_PLUGIN_TO_APP Answer(MagCharacterRecord record) => MagPluginRouting.ToMlsClient(assign
                ? MagEconomy212Codec.SerializeAssignWalletResponse(record != null, 0, 0, record != null ? new uint[MagWallet212Codec.ValueCount] : null,
                    record, ApplicationId, WireProtocolVersion)
                : MagEconomy212Codec.SerializeItemResponse(type == MagEconomy212Codec.PurchaseRequestType
                    ? MagEconomy212Codec.PurchaseResponseType : MagEconomy212Codec.RefundResponseType, record != null, record, ApplicationId, WireProtocolVersion),
                ApplicationId);
            if (CharacterStore?.EverythingOwned212 != true) { StorageStatus = detail + "/refused-no-economy"; return new[] { Answer(null) }; }
            if (!assign && itemId < 0) { StorageStatus = detail + "/refused-invalid-item"; return new[] { Answer(null) }; }
            try
            {
                var character = CharacterId == 0 || !MagDevelopmentAccountPolicy.ValidAccount(AuthenticatedAccount) ? null
                    : CharacterStore.ReadForAccount(AuthenticatedAccount).SingleOrDefault(row => row.Id == CharacterId);
                if (character == null) { StorageStatus = detail + "/identity-or-store-unavailable"; return new[] { Answer(null) }; }
                StorageStatus = detail + "/everything-owned";
                return new[] { Answer(character.ToRecord()) };
            }
            catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
            { StorageStatus = detail + "/storage-error-no-success"; return new[] { Answer(null) }; }
        }
    }
}
