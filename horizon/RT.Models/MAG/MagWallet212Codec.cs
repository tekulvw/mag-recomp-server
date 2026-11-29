using System;

namespace RT.Models.MAG
{
    /// <summary>
    /// Protocol 1793 wallet retrieval, new in 2.12 (wire IDs checked against the exact 2.12 engine).
    /// The request (0x0279) is the type alone, without the common RSA/transaction header. The
    /// response (0x027A) is MSB-first bits: a success bit, then, only when it is set, a 23-value
    /// block of 32-bit fields (five groups of one signed and three unsigned values, then three
    /// unsigned values). The values' meanings are unknown; they are kept raw.
    /// </summary>
    public static class MagWallet212Codec
    {
        public const ushort RequestMessageType = 0x0279;
        public const ushort ResponseMessageType = 0x027a;
        public const int ValueCount = 23;

        private static bool Selected(int applicationId, uint protocol) => applicationId == 20231 && protocol == 1793;

        public static bool IsRetrieveRequest(byte[] payload, int applicationId, uint protocol) =>
            Selected(applicationId, protocol) && payload != null && payload.Length == 2 &&
            payload[0] == RequestMessageType >> 8 && payload[1] == (RequestMessageType & 0xff);

        /// <summary>The response; <paramref name="values"/> is required (23 values) when successful and ignored otherwise.</summary>
        public static byte[] SerializeRetrieveResponse(bool success, uint[] values, int applicationId, uint protocol)
        {
            if (!Selected(applicationId, protocol)) throw new ArgumentException("Wallet messages require app 20231/protocol 1793.");
            if (success && (values == null || values.Length != ValueCount))
                throw new ArgumentException("A successful wallet response carries 23 values.", nameof(values));
            var writer = new MagBitWriter();
            writer.WriteUInt16(ResponseMessageType);
            writer.WriteBoolean(success);
            if (success) foreach (uint value in values) writer.WriteUInt32(value);
            return writer.ToArray();
        }

        public static bool TryParseRetrieveResponse(byte[] payload, int applicationId, uint protocol, out bool success, out uint[] values)
        {
            success = false; values = null;
            if (!Selected(applicationId, protocol) || payload == null || payload.Length < 3) return false;
            try
            {
                var reader = new MagBitReader(payload);
                if (reader.ReadUInt16() != ResponseMessageType) return false;
                success = reader.ReadBoolean();
                int expected = success ? 2 + (1 + ValueCount * 32 + 7) / 8 : 3;
                if (payload.Length != expected) return false;
                if (success)
                {
                    values = new uint[ValueCount];
                    for (int i = 0; i < ValueCount; i++) values[i] = reader.ReadUInt32();
                }
                return true;
            }
            catch (System.IO.InvalidDataException)
            { success = false; values = null; return false; }
        }
    }
}
