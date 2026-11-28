using System;
using System.Buffers.Binary;

namespace RT.Models.MAG
{
    /// <summary>Explicit offline 1793 clan query inspection. Requests use the
    /// selected outgoing outer 01FD and raw little-endian bodies, without RSA.
    /// Selected incoming routing separately uses 01FD. Response bodies are
    /// inverse-reader constructions, not observed native server output or live MLS support.</summary>
    public static class MagClan212Codec
    {
        public const ushort RequestMessageType = 0x01fd;
        public const ushort ResponseMessageType = 0x01fd;
        public const byte GetClanListType = 0x02;
        public const byte GetInvitationsType = 0x0e;
        public const byte SetEventsType = 0x15;
        public const uint EmptyStatus = 9;

        private static bool Selected(int applicationId, uint protocol) => applicationId == 20231 && protocol == 1793;
        private static bool Request(byte[] payload, int applicationId, uint protocol, byte subtype, int bytes) =>
            Selected(applicationId, protocol) && payload != null && payload.Length == bytes &&
            BinaryPrimitives.ReadUInt16BigEndian(payload) == RequestMessageType && payload[2] == subtype;
        public static bool TryParseGetClanListRequest(byte[] payload, int applicationId, uint protocol,
            out uint requestId, out uint accountId)
        {
            requestId = 0; accountId = 0;
            if (!Request(payload, applicationId, protocol, GetClanListType, 11)) return false;
            requestId = BinaryPrimitives.ReadUInt32LittleEndian(payload.AsSpan(3));
            accountId = BinaryPrimitives.ReadUInt32LittleEndian(payload.AsSpan(7));
            return true;
        }
        public static bool TryParseGetInvitationsRequest(byte[] payload, int applicationId, uint protocol,
            out uint requestId, out byte rawFlag, out uint accountId)
        {
            requestId = 0; rawFlag = 0; accountId = 0;
            if (!Request(payload, applicationId, protocol, GetInvitationsType, 12)) return false;
            requestId = BinaryPrimitives.ReadUInt32LittleEndian(payload.AsSpan(3)); rawFlag = payload[7];
            accountId = BinaryPrimitives.ReadUInt32LittleEndian(payload.AsSpan(8));
            return true;
        }
        public static bool TryParseSetEventsRequest(byte[] payload, int applicationId, uint protocol,
            out uint requestId, out byte rawEnabled)
        {
            requestId = 0; rawEnabled = 0;
            if (!Request(payload, applicationId, protocol, SetEventsType, 8)) return false;
            requestId = BinaryPrimitives.ReadUInt32LittleEndian(payload.AsSpan(3)); rawEnabled = payload[7];
            // The native writer emits a byte bool. Inspection retains the raw
            // byte without claiming noncanonical values enable a subscription.
            return true;
        }
        private static byte[] ResponseBody(byte subtype, uint requestId, uint status, int applicationId, uint protocol, bool final)
        {
            if (!Selected(applicationId, protocol)) throw new ArgumentException("Clan body requires app 20231/protocol 1793.");
            var result = new byte[final ? 10 : 9]; result[0] = subtype;
            BinaryPrimitives.WriteUInt32LittleEndian(result.AsSpan(1), requestId);
            BinaryPrimitives.WriteUInt32LittleEndian(result.AsSpan(5), status);
            if (final) result[9] = 1; // Full final byte, not a bit-header flag.
            return result;
        }
        public static byte[] SerializeNoClansBody(uint requestId, int applicationId, uint protocol) =>
            ResponseBody(GetClanListType, requestId, EmptyStatus, applicationId, protocol, true);
        public static byte[] SerializeNoInvitationsBody(uint requestId, int applicationId, uint protocol) =>
            ResponseBody(GetInvitationsType, requestId, EmptyStatus, applicationId, protocol, true);
        // Status is explicit caller data. Zero is an inspected acknowledgement
        // candidate, not a recovered native server/subscription default.
        public static byte[] SerializeSetEventsBody(uint requestId, uint status, int applicationId, uint protocol) =>
            ResponseBody(SetEventsType, requestId, status, applicationId, protocol, false);
        private static byte[] WrapResponse(byte[] body)
        {
            var result = new byte[body.Length + 2];
            BinaryPrimitives.WriteUInt16BigEndian(result, ResponseMessageType); body.CopyTo(result, 2);
            return result;
        }
        public static byte[] SerializeNoClansResponse(uint requestId, int applicationId, uint protocol) =>
            WrapResponse(SerializeNoClansBody(requestId, applicationId, protocol));
        public static byte[] SerializeNoInvitationsResponse(uint requestId, int applicationId, uint protocol) =>
            WrapResponse(SerializeNoInvitationsBody(requestId, applicationId, protocol));
        public static byte[] SerializeSetEventsResponse(uint requestId, uint status, int applicationId, uint protocol) =>
            WrapResponse(SerializeSetEventsBody(requestId, status, applicationId, protocol));
    }
}
