using System;

namespace RT.Models.MAG
{
    /// <summary>
    /// Protocol 1793 NetMessageUnlocks (0x0257, new in 2.12), sent by the client once after its MLS sign-in.
    /// It has no common header and no reply. Wire order (one MSB-first bit stream, no alignment):
    /// u16 type, u16 count A, A x s32, a one-bit flag, u16 count B, B x s32, then a 52-byte identity tail
    /// (the console's 16-byte OpenPSID and the 36-byte SceNpId) and zero to seven padding bits.
    /// <para>The flag is one bit, not a byte: everything after it, the tail included, sits one bit off the byte
    /// boundary. The last list byte therefore also holds the first seven bits of the OpenPSID, so the lists
    /// are only ever copied out through <see cref="Lists.ToPrefix"/>. A byte-wide flag gives the same message
    /// size for every list length, so the size cannot tell the two apart.</para>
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
            public bool Flag { get; init; }
            public int[] Title { get; init; }

            /// <summary>The message up to the identity tail, written again from the parsed fields: the bits that
            /// share the last byte with the tail are zero.</summary>
            public byte[] ToPrefix() => WriteLists(Owned, Flag, Title).ToArray();
        }

        public static bool IsMessage(byte[] payload) =>
            payload != null && payload.Length >= 2 && payload[0] == MessageType >> 8 && payload[1] == (MessageType & 0xff);

        /// <summary>Reads the two lists. False unless the message is exactly the lists plus the identity tail.</summary>
        public static bool TryParse(byte[] payload, out Lists lists) => TryParse(payload, out lists, out _);

        /// <summary>
        /// Reads the two lists, or names the first field that did not fit. The failure is a fixed stage name,
        /// followed for a message long enough to hold the tail by <c>owned-count=N</c>: the u16 right after the
        /// type, which lies before the tail. No other byte of the message, and none of the tail, is reported.
        /// </summary>
        public static bool TryParse(byte[] payload, out Lists lists, out string failure)
        {
            lists = null;
            failure = null;
            if (!IsMessage(payload)) { failure = "not-unlocks"; return false; }
            string stage = Read(payload, out lists);
            if (stage == null) return true;
            failure = payload.Length >= 4 + IdentityTailBytes ? $"{stage}/owned-count={(payload[2] << 8) | payload[3]}" : stage;
            return false;
        }

        private static string Read(byte[] payload, out Lists lists)
        {
            lists = null;
            var reader = new MagBitReader(payload);
            reader.ReadUInt16();
            string stage = TryReadList(reader, "owned", out var owned);
            if (stage != null) return stage;
            if (reader.RemainingBits < 1) return "flag-past-end";
            bool flag = reader.ReadBoolean();
            stage = TryReadList(reader, "title", out var title);
            if (stage != null) return stage;
            // Exactly the tail and less than a byte of padding. The padding shares its byte with the SceNpId,
            // so neither is looked at.
            int padding = reader.RemainingBits - 8 * IdentityTailBytes;
            if (padding < 0 || padding > 7) return "tail-not-52";
            lists = new Lists { Owned = owned, Flag = flag, Title = title };
            return null;
        }

        private static string TryReadList(MagBitReader reader, string name, out int[] values)
        {
            values = null;
            if (reader.RemainingBits < 16) return name + "-count-past-end";
            int count = reader.ReadUInt16();
            if (count > MaximumListLength) return name + "-count-over-bound";
            if (reader.RemainingBits < 32L * count) return name + "-list-past-end";
            values = new int[count];
            for (int i = 0; i < count; i++) values[i] = (int)reader.ReadUInt32();
            return null;
        }

        private static MagBitWriter WriteLists(int[] owned, bool flag, int[] title)
        {
            var writer = new MagBitWriter();
            writer.WriteUInt16(MessageType);
            writer.WriteUInt16((ushort)owned.Length); foreach (int value in owned) writer.WriteUInt32((uint)value);
            writer.WriteBoolean(flag);
            writer.WriteUInt16((ushort)title.Length); foreach (int value in title) writer.WriteUInt32((uint)value);
            return writer;
        }

        /// <summary>A synthetic message for tests and tools: the lists followed by a caller-supplied tail.</summary>
        public static byte[] Serialize(int[] owned, bool flag, int[] title, byte[] identityTail)
        {
            if (owned == null || title == null || owned.Length > MaximumListLength || title.Length > MaximumListLength)
                throw new ArgumentException("Unlock lists are required and bounded.");
            if (identityTail == null || identityTail.Length != IdentityTailBytes) throw new ArgumentException("The identity tail is 52 bytes.", nameof(identityTail));
            var writer = WriteLists(owned, flag, title);
            writer.WriteBytes(identityTail);
            return writer.ToArray();
        }
    }
}
