using RT.Models.MAG;

// Invented IDs/flags; no native resources or retained capture bytes.
internal static class Clan212WireChecks
{
    private static void Check(bool value, string message) {if (!value) throw new Exception(message);}
    private static void Reject(Action action)
    {try {action();} catch (ArgumentException) {return;} throw new Exception("Wrong clan profile accepted");}
    private static readonly byte[] List = Convert.FromHexString("01fd0244332211ddccbbaa");
    private static readonly byte[] Invitations = Convert.FromHexString("01fd0e44332211a5ddccbbaa");
    private static readonly byte[] Events = Convert.FromHexString("01fd1544332211fe");

    public static void Requests()
    {
        Check(MagClan212Codec.TryParseGetClanListRequest(List,20231,1793,out var request,out var account) &&
            request==0x11223344 && account==0xaabbccdd, "Clan list is not raw LE32");
        Check(MagClan212Codec.TryParseGetInvitationsRequest(Invitations,20231,1793,out request,out var flag,out account) &&
            request==0x11223344 && flag==0xa5 && account==0xaabbccdd, "Invitation flag/order changed");
        Check(MagClan212Codec.TryParseSetEventsRequest(Events,20231,1793,out request,out flag) &&
            request==0x11223344 && flag==0xfe, "SetEvents byte flag was normalized or lost");
        var parsers = new Func<byte[],int,uint,bool>[] {
            (p,a,v)=>MagClan212Codec.TryParseGetClanListRequest(p,a,v,out _,out _),
            (p,a,v)=>MagClan212Codec.TryParseGetInvitationsRequest(p,a,v,out _,out _,out _),
            (p,a,v)=>MagClan212Codec.TryParseSetEventsRequest(p,a,v,out _,out _)};
        var inputs = new[] {List,Invitations,Events};
        for (int i=0;i<inputs.Length;i++)
        {
            var wire=inputs[i];var parse=parsers[i];
            Check(!parse(null,20231,1793), "Null clan input accepted");
            for(int end=0;end<wire.Length;end++) Check(!parse(wire[..end],20231,1793), "Truncated clan body accepted");
            Check(!parse(wire.Concat(new byte[]{0}).ToArray(),20231,1793), "Trailing clan byte accepted");
            Check(!parse(wire,20231,1740) && !parse(wire,20230,1793) && !parse(wire,20231,1794), "Clan profile guessed");
            var old=(byte[])wire.Clone();old[1]=0xfc;Check(!parse(old,20231,1793), "Old clan outer accepted");
            var wrong=(byte[])wire.Clone();wrong[2]=0x7f;Check(!parse(wrong,20231,1793), "Unknown clan subtype guessed");
            Check(!MagMessageCodec.TryParseClientForProtocol(wire,20231,1793,out _), "Offline clan entered live dispatch");
            Check(!MagMessageCodec.TryParseForProtocol(wire,20231,1793,out _), "Clan direction guessed by general codec");
        }
        var oldInvitation=(byte[])Invitations.Clone();oldInvitation[2]=0x0d;
        Check(!parsers[1](oldInvitation,20231,1793), "Old invitation subtype accepted");
        var oldEvent=(byte[])Events.Clone();oldEvent[2]=0x14;
        Check(!parsers[2](oldEvent,20231,1793), "Old event subtype accepted");
        byte[] legacy=Convert.FromHexString("01fc0244332211ddccbbaa");
        Check(MagRetailClanCodec.TryParseGetClanListRequest(legacy,20231,out request,out account) && request==0x11223344 && account==0xaabbccdd,
            "Legacy clan parsing changed");
    }

    public static void ResponseBodies()
    {
        // These are inverse-reader bodies; selected incoming routing proves the outer separately.
        Check(MagClan212Codec.SerializeNoClansBody(0x11223344,20231,1793).SequenceEqual(Convert.FromHexString("02443322110900000001")),
            "No-clan body must use status9 and a full final byte");
        Check(MagClan212Codec.SerializeNoInvitationsBody(0x11223344,20231,1793).SequenceEqual(Convert.FromHexString("0e443322110900000001")),
            "No-invitation body layout changed");
        Check(MagClan212Codec.SerializeSetEventsBody(0x11223344,0,20231,1793).SequenceEqual(Convert.FromHexString("154433221100000000")),
            "SetEvents zero candidate status changed");
        Check(MagClan212Codec.SerializeSetEventsBody(0x11223344,0x89abcdef,20231,1793).SequenceEqual(Convert.FromHexString("1544332211efcdab89")),
            "SetEvents raw status lost");
        Check(MagClan212Codec.SerializeNoClansResponse(0x11223344,20231,1793).SequenceEqual(Convert.FromHexString("01fd02443322110900000001")),
            "Incoming clan-list outer/body changed");
        Check(MagClan212Codec.SerializeNoInvitationsResponse(0x11223344,20231,1793).SequenceEqual(Convert.FromHexString("01fd0e443322110900000001")),
            "Incoming invitation outer/body changed");
        Check(MagClan212Codec.SerializeSetEventsResponse(0x11223344,0,20231,1793).SequenceEqual(Convert.FromHexString("01fd154433221100000000")),
            "Incoming SetEvents outer/body changed");
        foreach(uint id in new uint[]{0,1,uint.MaxValue})
        {
            var list=MagClan212Codec.SerializeNoClansBody(id,20231,1793);
            Check(list.Length==10 && System.Buffers.Binary.BinaryPrimitives.ReadUInt32LittleEndian(list.AsSpan(1))==id && list[^1]==1,
                "Clan request ID boundary lost");
        }
        Reject(()=>MagClan212Codec.SerializeNoClansBody(1,20231,1740));
        Reject(()=>MagClan212Codec.SerializeNoInvitationsBody(1,20230,1793));
        Reject(()=>MagClan212Codec.SerializeSetEventsBody(1,0,20231,1794));
        Check(MagRetailClanCodec.SerializeNoClansResponse(0x11223344).SequenceEqual(Convert.FromHexString("01fc02443322110a00000001")),
            "Legacy no-clan status changed");
        // Invitation direction is inherently ambiguous by subtype/length. Keep explicit API roles.
        var responseWithPrefix=new byte[]{0x01,0xfd}.Concat(MagClan212Codec.SerializeNoInvitationsBody(0x11223344,20231,1793)).ToArray();
        Check(responseWithPrefix.Length==Invitations.Length && !MagMessageCodec.TryParseForProtocol(responseWithPrefix,20231,1793,out _),
            "An ambiguous clan response entered automatic decoding");
    }

    // The exact 1793 "no clan" replies a real 2.12 client accepted at the main menu. Statuses 0, 1 and
    // 9 are success in the 2.12 clan reply handlers; the 1740 list status 10 is an error there, and the
    // events (0x15) ack has no final byte. Do not change these to the 1740 values.
    public static void LiveReplyPins()
    {
        Check(MagClan212Codec.SerializeNoClansResponse(0x00000001,20231,1793).SequenceEqual(Convert.FromHexString("01fd02010000000900000001")),
            "1793 no-clans reply changed");
        Check(MagClan212Codec.SerializeNoInvitationsResponse(0x00000004,20231,1793).SequenceEqual(Convert.FromHexString("01fd0e040000000900000001")),
            "1793 no-invitations reply changed");
        Check(MagClan212Codec.SerializeSetEventsResponse(0x00000002,0,20231,1793).SequenceEqual(Convert.FromHexString("01fd150200000000000000")),
            "1793 events ack changed");
        Check(MagClan212Codec.EmptyStatus == 9 && MagClan212Codec.EmptyStatus != MagRetailClanCodec.StatusNoResults,
            "1793 empty status must stay 9, not the 1740 list status");
    }
}
