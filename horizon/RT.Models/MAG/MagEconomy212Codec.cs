using System;
using System.IO;

namespace RT.Models.MAG
{
    /// <summary>
    /// Protocol 1793 Supply Depot (economy) messages, new in 2.12. None carries the common RSA/transaction
    /// header; bodies are MSB-first bits after the 16-bit type.
    /// <list type="bullet">
    /// <item>0x0275 purchase and 0x0277 refund: a signed 16-bit economy item ID (-1 = none).</item>
    /// <item>0x0276 / 0x0278: a success bit and, only on success, the full 1793 character record.</item>
    /// <item>0x027B assign wallet entry: two signed 32-bit values.</item>
    /// <item>0x027C: a success bit, two unsigned 32-bit values (always present) and, only on success, the
    /// 23-value wallet block (see <see cref="MagWallet212Codec"/>) and the full 1793 record.</item>
    /// </list>
    /// </summary>
    public static class MagEconomy212Codec
    {
        public const ushort PurchaseRequestType = 0x0275, PurchaseResponseType = 0x0276;
        public const ushort RefundRequestType = 0x0277, RefundResponseType = 0x0278;
        public const ushort AssignWalletRequestType = 0x027b, AssignWalletResponseType = 0x027c;

        private static bool Selected(int applicationId, uint protocol) => applicationId == 20231 && protocol == 1793;
        private static void Require(int applicationId, uint protocol)
        { if (!Selected(applicationId, protocol)) throw new ArgumentException("Economy messages require app 20231/protocol 1793."); }

        /// <summary>The 16-bit type of a 1793 economy request, or null for any other payload.</summary>
        public static ushort? RequestType(byte[] payload, int applicationId, uint protocol)
        {
            if (!Selected(applicationId, protocol) || payload == null || payload.Length < 2) return null;
            ushort type = (ushort)((payload[0] << 8) | payload[1]);
            return type is PurchaseRequestType or RefundRequestType or AssignWalletRequestType ? type : null;
        }

        /// <summary>A purchase (0x0275) or refund (0x0277) request: exactly the type and a signed 16-bit item ID.</summary>
        public static bool TryParseItemRequest(byte[] payload, int applicationId, uint protocol, out ushort type, out short itemId)
        {
            type = 0; itemId = 0;
            if (RequestType(payload, applicationId, protocol) is not ushort found || found == AssignWalletRequestType || payload.Length != 4) return false;
            type = found; itemId = unchecked((short)((payload[2] << 8) | payload[3]));
            return true;
        }

        public static byte[] SerializeItemRequest(ushort type, short itemId, int applicationId, uint protocol)
        {
            Require(applicationId, protocol);
            if (type is not (PurchaseRequestType or RefundRequestType)) throw new ArgumentException("Not an economy item request type.", nameof(type));
            return new[] { (byte)(type >> 8), (byte)type, unchecked((byte)(itemId >> 8)), unchecked((byte)itemId) };
        }

        /// <summary>An assign-wallet request (0x027B): exactly the type and two signed 32-bit values.</summary>
        public static bool TryParseAssignWalletRequest(byte[] payload, int applicationId, uint protocol, out int first, out int second)
        {
            first = 0; second = 0;
            if (RequestType(payload, applicationId, protocol) != AssignWalletRequestType || payload.Length != 10) return false;
            var reader = new MagBitReader(payload); reader.ReadUInt16();
            first = unchecked((int)reader.ReadUInt32()); second = unchecked((int)reader.ReadUInt32());
            return true;
        }

        public static byte[] SerializeAssignWalletRequest(int first, int second, int applicationId, uint protocol)
        {
            Require(applicationId, protocol);
            var writer = new MagBitWriter();
            writer.WriteUInt16(AssignWalletRequestType); writer.WriteUInt32(unchecked((uint)first)); writer.WriteUInt32(unchecked((uint)second));
            return writer.ToArray();
        }

        /// <summary>The purchase (0x0276) or refund (0x0278) answer; <paramref name="record"/> is required on success and ignored otherwise.</summary>
        public static byte[] SerializeItemResponse(ushort type, bool success, MagCharacterRecord record, int applicationId, uint protocol)
        {
            Require(applicationId, protocol);
            if (type is not (PurchaseResponseType or RefundResponseType)) throw new ArgumentException("Not an economy item response type.", nameof(type));
            if (success && record == null) throw new ArgumentException("A successful economy answer carries the record.", nameof(record));
            var writer = new MagBitWriter();
            writer.WriteUInt16(type); writer.WriteBoolean(success);
            if (success) MagMessageCodec.WriteRecord212(writer, record);
            return writer.ToArray();
        }

        public static bool TryParseItemResponse(byte[] payload, int applicationId, uint protocol, out ushort type, out bool success, out MagCharacterRecord record)
        {
            type = 0; success = false; record = null;
            if (!Selected(applicationId, protocol) || payload == null || payload.Length < 3) return false;
            try
            {
                var reader = new MagBitReader(payload);
                type = reader.ReadUInt16();
                if (type is not (PurchaseResponseType or RefundResponseType)) return false;
                success = reader.ReadBoolean();
                if (success) record = MagMessageCodec.ReadRecord212(reader);
                return reader.HasOnlyZeroPadding();
            }
            catch (Exception error) when (error is InvalidDataException || error is ArgumentException || error is IndexOutOfRangeException)
            { type = 0; success = false; record = null; return false; }
        }

        /// <summary>The assign-wallet answer (0x027C). The two values are always written; the wallet (23 values) and
        /// record are required on success and ignored otherwise.</summary>
        public static byte[] SerializeAssignWalletResponse(bool success, uint first, uint second, uint[] wallet, MagCharacterRecord record,
            int applicationId, uint protocol)
        {
            Require(applicationId, protocol);
            if (success && (wallet?.Length != MagWallet212Codec.ValueCount || record == null))
                throw new ArgumentException("A successful assign-wallet answer carries the 23-value wallet and the record.");
            var writer = new MagBitWriter();
            writer.WriteUInt16(AssignWalletResponseType); writer.WriteBoolean(success); writer.WriteUInt32(first); writer.WriteUInt32(second);
            if (success)
            {
                foreach (uint value in wallet) writer.WriteUInt32(value);
                MagMessageCodec.WriteRecord212(writer, record);
            }
            return writer.ToArray();
        }

        public static bool TryParseAssignWalletResponse(byte[] payload, int applicationId, uint protocol, out bool success, out uint first, out uint second,
            out uint[] wallet, out MagCharacterRecord record)
        {
            success = false; first = 0; second = 0; wallet = null; record = null;
            if (!Selected(applicationId, protocol) || payload == null || payload.Length < 11) return false;
            try
            {
                var reader = new MagBitReader(payload);
                if (reader.ReadUInt16() != AssignWalletResponseType) return false;
                success = reader.ReadBoolean(); first = reader.ReadUInt32(); second = reader.ReadUInt32();
                if (success)
                {
                    wallet = new uint[MagWallet212Codec.ValueCount];
                    for (int i = 0; i < wallet.Length; i++) wallet[i] = reader.ReadUInt32();
                    record = MagMessageCodec.ReadRecord212(reader);
                }
                return reader.HasOnlyZeroPadding();
            }
            catch (Exception error) when (error is InvalidDataException || error is ArgumentException || error is IndexOutOfRangeException)
            { success = false; first = 0; second = 0; wallet = null; record = null; return false; }
        }
    }
}
