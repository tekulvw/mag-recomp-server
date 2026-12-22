namespace RT.Models.MAG
{
    // Explicit offline 1793 models. Internal IDs remain canonical; the helper
    // writes selected1793 IDs. None inherits a live legacy queue/request type.
    public abstract class MagQueue212ClientMessage : MagPluginClientMessage { }
    public sealed class MagJoinGame212Request : MagQueue212ClientMessage
    {
        public override ushort MessageType => 0x0012;
        public byte Kind { get; set; }
        // Selected native kind1 uses a mode bitmask in Value0. Retain both words.
        public uint Value0 { get; set; }
        public uint Value1 { get; set; }
        public byte ClientType { get; set; }
        public uint PartyId { get; set; }
    }
    public sealed class MagJoinGame212Response : MagQueue212ClientMessage
    {
        public override ushort MessageType => 0x0013;
        // Labels follow the existing endpoint model; service policy is unqualified.
        public sbyte Result { get; set; }
        public uint MediusWorldUid { get; set; }
        public ushort ConnectionType { get; set; }
        public ushort AddressType { get; set; }
        public byte[] ServerAddress { get; set; } = new byte[16];
        public ushort ServerPort { get; set; }
        public uint WorldId { get; set; }
        public byte[] AccessKey { get; set; } = new byte[17];
        public uint Piuid { get; set; }
    }
    public sealed class MagJoinGame212Update : MagQueue212ClientMessage
    {
        public override ushort MessageType => 0x0014;
        public bool Success { get; set; }
        public sbyte QueuedType { get; set; }
        public uint[] QueueSizes { get; set; } = new uint[18];
    }
    public sealed class MagCancelJoin212Request : MagQueue212ClientMessage
    {
        public override ushort MessageType => 0x0015;
        public uint PartyId { get; set; }
    }
    public sealed class MagJoinGame212Confirm : MagMessage
    {
        public override ushort MessageType => 0x0039;
        // Native server-message header has transaction only, without RSA words.
        public int TransactionId { get; set; }
        public uint Mask { get; set; }
        public sbyte Result { get; set; }
        public bool Flag { get; set; }
        public uint Value { get; set; }
    }
    public sealed class MagServerStatus212Request : MagQueue212ClientMessage
    {
        public override ushort MessageType => 0x024b;
    }
    public sealed class MagQueueControl212
    {
        public ushort Value { get; set; }
        public bool[] Flags { get; set; } = new bool[4];
    }
    /// <summary>NetMessageQueueControls: which Deploy queues are open. Server to client, unsolicited; it replaces
    /// everything the client holds. 683 bits with the type and common header, so 86 bytes; the client ignores
    /// a shorter message.</summary>
    public sealed class MagQueueControls212 : MagQueue212ClientMessage
    {
        // The 1793 wire ID; no 1740 counterpart is known.
        public override ushort MessageType => 0x01fe;
        /// <summary>By 2.12 game type 0..5: Value is the minimum level; Flags are clan, then enabled for
        /// Valor, Raven and S.V.E.R. The same row as in the status reply, where the client discards it.</summary>
        public MagQueueControl212[] Rows { get; set; } = new MagQueueControl212[6];
        /// <summary>Clan Deploy available, then two flags of unknown meaning.</summary>
        public bool[] ControlFlags { get; set; } = new bool[3];
        public MagQueueControls212()
        {
            for (int i = 0; i < Rows.Length; i++) Rows[i] = new MagQueueControl212();
        }
    }
    public sealed class MagServerStatus212Tail
    {
        public uint[] Words0 { get; set; } = new uint[5];
        public bool[] Flags { get; set; } = new bool[2];
        // Native float32 fields at+1e4/+1e8. Preserve all IEEE bits without
        // assigning units, finite-only rules or a gameplay interpretation.
        public uint[] FloatBits { get; set; } = new uint[2];
        public uint[] Words1 { get; set; } = new uint[6];
        public uint Value { get; set; }
    }
    public sealed class MagServerStatus212Response : MagQueue212ClientMessage
    {
        public override ushort MessageType => 0x024c;
        // Native offsets label unknown structures; six rows are flattened row-major.
        public uint[] Counters0 { get; set; } = new uint[18]; // +5c
        public uint[] Counters1 { get; set; } = new uint[18]; // +a4
        public sbyte[] ContractValues { get; set; } = new sbyte[15]; // +ec, five rows
        public uint[] Counters2 { get; set; } = new uint[18]; // +12c
        public uint[] Values174 { get; set; } = new uint[6];
        public uint[] Values18c { get; set; } = new uint[6];
        public MagQueueControl212[] QueueControls { get; set; } = new MagQueueControl212[6]; // +1a4
        public bool[] ControlFlags { get; set; } = new bool[3];
        public MagServerStatus212Tail Tail { get; set; } = new MagServerStatus212Tail(); // +1cc
        public MagServerStatus212Response()
        {
            for (int i = 0; i < QueueControls.Length; i++) QueueControls[i] = new MagQueueControl212();
        }
    }
}
