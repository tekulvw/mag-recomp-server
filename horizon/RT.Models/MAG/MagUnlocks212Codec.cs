using System;

namespace RT.Models.MAG
{
    /// <summary>
    /// Protocol 1793 NetMessageUnlocks (0x0257, new in 2.12), sent by the client once after its MLS sign-in.
    /// It has no common header and no reply. Wire order (all byte-aligned, big-endian):
    /// u16 type, u16 count A, A x s32, u8 flag, u16 count B, B x s32, then a 52-byte identity tail
    /// (the console's 16-byte OpenPSID and the 36-byte SceNpId).
    /// <para>The two lists are 0-based indices into the client's own product tables: A the products it
    /// considers owned, B the products of its running title. They are not entitlement IDs. The identity
    /// tail is never parsed, kept or returned: callers only learn that it is present.</para>
    /// </summary>
    public static class MagUnlocks212Codec
    {
        public const ushort MessageType = 0x0257;
        /// <summary>The OpenPSID (two u64) and SceNpId (36 bytes) that end the message.</summary>
        public const int IdentityTailBytes = 16 + 36;
        /// <summary>A bound on each list; the client's product tables are far smaller.</summary>
        public const int MaximumListLength = 256;

        public sealed class Lists
        {
            public int[] Owned { get; init; }
            public byte Flag { get; init; }
            public int[] Title { get; init; }
            /// <summary>Bytes before the identity tail: type, both lists and the flag.</summary>
            public int PrefixLength { get; init; }
        }

        public static bool IsMessage(byte[] payload) =>
            payload != null && payload.Length >= 2 && payload[0] == MessageType >> 8 && payload[1] == (MessageType & 0xff);

        /// <summary>Reads the two lists. False unless the message is exactly the lists plus the identity tail.</summary>
        public static bool TryParse(byte[] payload, out Lists lists)
        {
            lists = null;
            if (!IsMessage(payload)) return false;
            int offset = 2;
            if (!TryReadList(payload, ref offset, out var owned)) return false;
            if (offset + 1 > payload.Length) return false;
            byte flag = payload[offset++];
            if (!TryReadList(payload, ref offset, out var title)) return false;
            if (payload.Length - offset != IdentityTailBytes) return false;
            lists = new Lists { Owned = owned, Flag = flag, Title = title, PrefixLength = offset };
            return true;
        }

        private static bool TryReadList(byte[] payload, ref int offset, out int[] values)
        {
            values = null;
            if (offset + 2 > payload.Length) return false;
            int count = (payload[offset] << 8) | payload[offset + 1];
            offset += 2;
            if (count > MaximumListLength || offset + 4L * count > payload.Length) return false;
            values = new int[count];
            for (int i = 0; i < count; i++, offset += 4)
                values[i] = (payload[offset] << 24) | (payload[offset + 1] << 16) | (payload[offset + 2] << 8) | payload[offset + 3];
            return true;
        }

        /// <summary>A synthetic message for tests and tools: the lists followed by a caller-supplied tail.</summary>
        public static byte[] Serialize(int[] owned, byte flag, int[] title, byte[] identityTail)
        {
            if (owned == null || title == null || owned.Length > MaximumListLength || title.Length > MaximumListLength)
                throw new ArgumentException("Unlock lists are required and bounded.");
            if (identityTail == null || identityTail.Length != IdentityTailBytes) throw new ArgumentException("The identity tail is 52 bytes.", nameof(identityTail));
            var result = new byte[2 + 2 + 4 * owned.Length + 1 + 2 + 4 * title.Length + IdentityTailBytes];
            int offset = 0;
            void U16(int value) { result[offset++] = (byte)(value >> 8); result[offset++] = (byte)value; }
            void S32(int value) { result[offset++] = (byte)(value >> 24); result[offset++] = (byte)(value >> 16); result[offset++] = (byte)(value >> 8); result[offset++] = (byte)value; }
            U16(MessageType);
            U16(owned.Length); foreach (int value in owned) S32(value);
            result[offset++] = flag;
            U16(title.Length); foreach (int value in title) S32(value);
            identityTail.CopyTo(result, offset);
            return result;
        }
    }
}
