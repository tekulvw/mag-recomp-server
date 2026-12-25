using System;

namespace RT.Models.MAG
{
    // Called only by the explicitly selected general1793 inspection codec.
    // Fixed bounds and raw fields establish wire representation, not queue policy.
    internal static class MagQueue212Codec
    {
        internal static bool IsMessageType(ushort type) => type is 0x0012 or 0x0013 or 0x0014 or 0x0015 or 0x003b or 0x01fe or 0x0263 or 0x0264;
        internal static bool IsMessage(MagMessage message) => message is MagQueue212ClientMessage or MagJoinGame212Confirm;
        internal static bool TryParse(byte[] payload, out MagMessage message)
        {
            message = null;
            var reader = new MagBitReader(payload);
            MagMessage parsed = reader.ReadUInt16() switch {
                0x0012 => new MagJoinGame212Request(), 0x0013 => new MagJoinGame212Response(),
                0x0014 => new MagJoinGame212Update(), 0x0015 => new MagCancelJoin212Request(),
                0x003b => new MagJoinGame212Confirm(), 0x0263 => new MagServerStatus212Request(),
                0x0264 => new MagServerStatus212Response(), 0x01fe => new MagQueueControls212(), _ => null};
            if (parsed == null) return false;
            if (parsed is MagPluginClientMessage common) MagMessageCodec.ReadHeader(reader, common);
            switch (parsed)
            {
                case MagJoinGame212Request join:
                    join.Kind = reader.ReadByte(); join.Value0 = reader.ReadUInt32(); join.Value1 = reader.ReadUInt32();
                    join.ClientType = reader.ReadByte(); join.PartyId = reader.ReadUInt32(); break;
                case MagJoinGame212Response join:
                    join.Result = unchecked((sbyte)reader.ReadByte()); join.MediusWorldUid = reader.ReadUInt32();
                    join.ConnectionType = reader.ReadUInt16(); join.AddressType = reader.ReadUInt16();
                    join.ServerAddress = reader.ReadBytes(16); join.ServerPort = reader.ReadUInt16();
                    join.WorldId = reader.ReadUInt32(); join.AccessKey = reader.ReadBytes(17); join.Piuid = reader.ReadUInt32(); break;
                case MagJoinGame212Update update:
                    update.Success = reader.ReadBoolean(); update.QueuedType = unchecked((sbyte)reader.ReadByte());
                    update.QueueSizes = ReadWords(reader, 18); break;
                case MagCancelJoin212Request cancel:
                    cancel.PartyId = reader.ReadUInt32(); break;
                case MagJoinGame212Confirm confirm:
                    confirm.TransactionId = unchecked((int)reader.ReadUInt32()); confirm.Mask = reader.ReadUInt32();
                    confirm.Result = unchecked((sbyte)reader.ReadByte()); confirm.Flag = reader.ReadBoolean(); confirm.Value = reader.ReadUInt32(); break;
                case MagQueueControls212 controls:
                    ReadControls(reader, controls.Rows); controls.ControlFlags = ReadFlags(reader, 3); break;
                case MagServerStatus212Response status:
                    status.Counters0 = ReadWords(reader, 18); status.Counters1 = ReadWords(reader, 18);
                    for (int i = 0; i < 15; i++) status.ContractValues[i] = unchecked((sbyte)reader.ReadByte());
                    status.Counters2 = ReadWords(reader, 18); status.Values174 = ReadWords(reader, 6); status.Values18c = ReadWords(reader, 6);
                    ReadControls(reader, status.QueueControls);
                    status.ControlFlags = ReadFlags(reader, 3); status.Tail.Words0 = ReadWords(reader, 5);
                    status.Tail.Flags = ReadFlags(reader, 2); status.Tail.FloatBits = ReadWords(reader, 2);
                    status.Tail.Words1 = ReadWords(reader, 6); status.Tail.Value = reader.ReadUInt32(); break;
            }
            if (!reader.HasOnlyZeroPadding()) return false;
            message = parsed;
            return true;
        }
        internal static byte[] Serialize(MagMessage message)
        {
            ushort type = message switch {
                MagJoinGame212Request => 0x0012, MagJoinGame212Response => 0x0013,
                MagJoinGame212Update => 0x0014, MagCancelJoin212Request => 0x0015,
                MagJoinGame212Confirm => 0x003b, MagServerStatus212Request => 0x0263,
                MagServerStatus212Response => 0x0264, MagQueueControls212 => 0x01fe, _ => throw new ArgumentException("Unknown 1793 queue model.", nameof(message))};
            var writer = new MagBitWriter(); writer.WriteUInt16(type);
            if (message is MagPluginClientMessage common) MagMessageCodec.WriteHeader(writer, common);
            switch (message)
            {
                case MagJoinGame212Request join:
                    writer.WriteByte(join.Kind); writer.WriteUInt32(join.Value0); writer.WriteUInt32(join.Value1);
                    writer.WriteByte(join.ClientType); writer.WriteUInt32(join.PartyId); break;
                case MagJoinGame212Response join:
                    Require(join.ServerAddress, 16, nameof(join.ServerAddress)); Require(join.AccessKey, 17, nameof(join.AccessKey));
                    writer.WriteByte(unchecked((byte)join.Result)); writer.WriteUInt32(join.MediusWorldUid);
                    writer.WriteUInt16(join.ConnectionType); writer.WriteUInt16(join.AddressType); writer.WriteBytes(join.ServerAddress);
                    writer.WriteUInt16(join.ServerPort); writer.WriteUInt32(join.WorldId); writer.WriteBytes(join.AccessKey); writer.WriteUInt32(join.Piuid); break;
                case MagJoinGame212Update update:
                    writer.WriteBoolean(update.Success); writer.WriteByte(unchecked((byte)update.QueuedType)); WriteWords(writer, update.QueueSizes, 18); break;
                case MagCancelJoin212Request cancel:
                    writer.WriteUInt32(cancel.PartyId); break;
                case MagJoinGame212Confirm confirm:
                    writer.WriteUInt32(unchecked((uint)confirm.TransactionId)); writer.WriteUInt32(confirm.Mask);
                    writer.WriteByte(unchecked((byte)confirm.Result)); writer.WriteBoolean(confirm.Flag); writer.WriteUInt32(confirm.Value); break;
                case MagQueueControls212 controls:
                    WriteControls(writer, controls.Rows); WriteFlags(writer, controls.ControlFlags, 3); break;
                case MagServerStatus212Response status:
                    WriteWords(writer, status.Counters0, 18); WriteWords(writer, status.Counters1, 18);
                    Require(status.ContractValues, 15, nameof(status.ContractValues));
                    foreach (sbyte value in status.ContractValues) writer.WriteByte(unchecked((byte)value));
                    WriteWords(writer, status.Counters2, 18); WriteWords(writer, status.Values174, 6); WriteWords(writer, status.Values18c, 6);
                    WriteControls(writer, status.QueueControls);
                    WriteFlags(writer, status.ControlFlags, 3);
                    if (status.Tail == null) throw new ArgumentException("Missing 1793 status tail.");
                    WriteWords(writer, status.Tail.Words0, 5); WriteFlags(writer, status.Tail.Flags, 2);
                    WriteWords(writer, status.Tail.FloatBits, 2); WriteWords(writer, status.Tail.Words1, 6); writer.WriteUInt32(status.Tail.Value); break;
            }
            return writer.ToArray();
        }
        private static void ReadControls(MagBitReader reader, MagQueueControl212[] rows)
        {foreach (var control in rows) {control.Value = reader.ReadUInt16(); control.Flags = ReadFlags(reader, 4);}}
        private static void WriteControls(MagBitWriter writer, MagQueueControl212[] rows)
        {
            Require(rows, 6, "queue controls");
            foreach (var control in rows)
            {
                if (control == null) throw new ArgumentException("Missing 1793 queue control.");
                writer.WriteUInt16(control.Value); WriteFlags(writer, control.Flags, 4);
            }
        }
        private static void Require<T>(T[] values, int count, string field)
        {if (values == null || values.Length != count) throw new ArgumentException("Wrong fixed 1793 field width: " + field);}
        private static uint[] ReadWords(MagBitReader reader, int count)
        {var result = new uint[count]; for (int i = 0; i < count; i++) result[i] = reader.ReadUInt32(); return result;}
        private static bool[] ReadFlags(MagBitReader reader, int count)
        {var result = new bool[count]; for (int i = 0; i < count; i++) result[i] = reader.ReadBoolean(); return result;}
        private static void WriteWords(MagBitWriter writer, uint[] values, int count)
        {Require(values, count, "words"); foreach (uint value in values) writer.WriteUInt32(value);}
        private static void WriteFlags(MagBitWriter writer, bool[] values, int count)
        {Require(values, count, "flags"); foreach (bool value in values) writer.WriteBoolean(value);}
    }
}
