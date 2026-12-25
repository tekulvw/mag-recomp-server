using System.Text;
using RT.Models.MAG;
using Server.Medius;

// Invented ticket bytes, RSA words and payloads built in memory; no client data or captures.
internal static class PayloadLogChecks
{
    static void Check(bool condition, string message)
    {
        if (!condition) throw new Exception(message);
    }

    // A recognisable synthetic secret, long enough that any leak of it shows up in a window search.
    static readonly byte[] Secret = Encoding.ASCII.GetBytes("SYNTHETIC-BEARER-TICKET-0123456789-not-a-real-ticket");

    // Message ID, sixteen nonzero RSA words, a transaction id, chunk sizes, then the secret: the
    // shape of an NP authenticate request in either protocol.
    static byte[] TicketShaped(ushort id)
    {
        var payload = new List<byte> { (byte)(id >> 8), (byte)id };
        for (int i = 0; i < 64; i++) payload.Add((byte)(0x40 + i));
        payload.AddRange(new byte[] { 0, 0, 0, 7, 0, (byte)Secret.Length, 0, (byte)Secret.Length, 1 });
        payload.AddRange(Secret);
        return payload.ToArray();
    }

    // True when the line holds any eight consecutive bytes of the region, in hex of either case or as text.
    static bool Leaks(string line, byte[] region)
    {
        for (int start = 0; start + 8 <= region.Length; start++)
        {
            string hex = Convert.ToHexString(region, start, 8);
            if (line.Contains(hex, StringComparison.OrdinalIgnoreCase) ||
                line.Contains(Encoding.ASCII.GetString(region, start, 8), StringComparison.Ordinal)) return true;
        }
        return false;
    }

    static IEnumerable<string> Lines(int applicationId, byte[] payload)
    {
        yield return MagPayloadLog.RetailNoReplyLine(applicationId, 1, payload);
        yield return MagPayloadLog.MlsUnhandledLine(applicationId, 1, payload, "unknown-or-malformed-type");
        yield return MagPayloadLog.Describe(applicationId, payload);
    }

    public static void Run()
    {
        // Credential IDs: 2.12's NP ticket (0x0036) and login (0x0030), 1.0's retail NP authenticate
        // (0x0034) and login (0x002e), and the prototype's (0x0031, 0x002b). Length only, no digest.
        foreach (ushort id in new ushort[] { 0x0036, 0x0030, 0x0034, 0x002e, 0x0031, 0x002b })
        {
            var payload = TicketShaped(id);
            Check(MagPayloadLog.IsCredentialMessage(id), $"0x{id:x4} is not a credential message");
            foreach (int app in new[] { 20231, 20230, 0 })
                foreach (var line in Lines(app, payload))
                {
                    Check(!Leaks(line, Secret) && !Leaks(line, payload[2..66]), $"0x{id:x4} app={app} leaked into: {line}");
                    Check(!line.Contains("hmac", StringComparison.Ordinal), $"0x{id:x4} app={app} logged a digest: {line}");
                }
            Check(MagPayloadLog.RetailNoReplyLine(20231, 1, payload) ==
                $"RETAIL MAG no-reply app=20231 plugin=1 appMessage=0x{id:X4} length={payload.Length} payload=redacted(credential)",
                $"0x{id:x4} no-reply line lost its ID or length");
        }
        // A 1.0 NP authenticate built by the codec, whatever its RSA words, is redacted too.
        var chunk = new byte[900]; Secret.CopyTo(chunk, 0);
        var npAuth = MagMessageCodec.SerializeForApplication(new MagRetailNpAuthenticateRequest
            { FullTicketSize = (ushort)Secret.Length, TicketChunkSize = (ushort)Secret.Length, TicketChunk = chunk, LastMessage = true }, 20231);
        Check(MagMessageCodec.TryParseClientForApplication(npAuth, 20231, out var parsedAuth) && parsedAuth is MagRetailNpAuthenticateRequest,
            "The synthetic 1.0 NP authenticate does not parse");
        Check(MagPayloadLog.Describe(20231, npAuth) == "redacted(credential)", "A codec-built 1.0 NP authenticate was not redacted");

        // Unknown and longer than the clear limit (here 2.12's Unlocks ID, whose tail is the console's
        // OpenPSID and the player's NP ID): a keyed digest that matches equal payloads only.
        var unknown = new byte[] { 0x02, 0x57 }.Concat(Secret).Concat(Secret).ToArray();
        foreach (int app in new[] { 20231, 20230, 0 })
            foreach (var line in Lines(app, unknown))
                Check(!Leaks(line, Secret) && line.Contains("redacted(unknown,hmac=", StringComparison.Ordinal), $"Unknown payload app={app} leaked into: {line}");
        string digest = MagPayloadLog.Describe(20231, unknown);
        var other = (byte[])unknown.Clone(); other[^1] ^= 1;
        Check(digest == MagPayloadLog.Describe(20231, (byte[])unknown.Clone()) && digest != MagPayloadLog.Describe(20231, other) &&
            digest.Length == "redacted(unknown,hmac=)".Length + 16, "Unknown payload digests do not identify equal payloads");
        Check(MagPayloadLog.Describe(20231, new byte[MagPayloadLog.ClearBytes + 1]).StartsWith("redacted(unknown", StringComparison.Ordinal),
            "An unknown payload one byte over the clear limit kept its hex");

        // Short unknown payloads and ones this build parses keep their hex, as before.
        byte[] small = { 0x7F, 0xF0, 0x02, 0x00, 0x00, 0x00, 0x09 };
        Check(MagPayloadLog.Describe(20231, small) == "7ff00200000009" && MagPayloadLog.Describe(20231, new byte[MagPayloadLog.ClearBytes]) ==
            new string('0', 2 * MagPayloadLog.ClearBytes), "A short unknown payload lost its hex");
        var request = new MagCharacterDataRequest { TransactionId = 4, QueryKind = 2, AccountId = 1, RequestId = 1 };
        var known = MagMessageCodec.SerializeForApplication(request, 20231);
        Check(MagPayloadLog.Describe(20231, known) == Convert.ToHexString(known).ToLowerInvariant(), "A parsed 1.0 request lost its hex");
        Check(MagPayloadLog.Describe(20231, known, 64) == Convert.ToHexString(known, 0, Math.Min(64, known.Length)).ToLowerInvariant() + (known.Length > 64 ? "..." : ""),
            "The MLS head limit changed");
        var keepAlive = MagMessageCodec.SerializeForApplication(new MagKeepAlive(), 20231);
        Check(MagPayloadLog.Describe(20231, keepAlive) == Convert.ToHexString(keepAlive).ToLowerInvariant(), "A parsed headerless message lost its hex");

        // A parsed request with nonzero RSA words keeps its body but not those words.
        for (int i = 0; i < 16; i++) request.RsaWords[i] = 0xA5A50000u + (uint)i;
        var keyed = MagMessageCodec.SerializeForApplication(request, 20231);
        string masked = MagPayloadLog.Describe(20231, keyed);
        var zeroed = (byte[])keyed.Clone(); Array.Clear(zeroed, 2, 64);
        Check(!Leaks(masked, keyed[2..66]) && masked == Convert.ToHexString(zeroed).ToLowerInvariant() + " (rsa-header-masked)",
            "A parsed request's RSA words reached the log");

        // A 1793 session reads IDs as 2.12 does. Its Unlocks message carries identities, so it gets no
        // digest at any length; credentials stay redacted; a parsed 2.12 request keeps its hex.
        foreach (var body in new[] { unknown, unknown[..10] })
            foreach (var line in new[] { MagPayloadLog.RetailNoReplyLine(20231, 1, body, 1793), MagPayloadLog.MlsUnhandledLine(20231, 1, body, "r", 1793) })
                Check(line.EndsWith("=redacted(identity)", StringComparison.Ordinal), $"A 1793 Unlocks message reached the log: {line}");
        Check(MagPayloadLog.Describe(20231, TicketShaped(0x0036), protocol: 1793) == "redacted(credential)", "A 1793 ticket was not redacted");
        var request212 = MagMessageCodec.SerializeForProtocol(new MagCharacterDataRequest { TransactionId = 4, QueryKind = 2, AccountId = 1, RequestId = 1 }, 20231, 1793);
        Check(MagPayloadLog.Describe(20231, request212, protocol: 1793) == Convert.ToHexString(request212).ToLowerInvariant(), "A parsed 2.12 request lost its hex");
        Check(MagPayloadLog.Describe(20231, null) == "" && MagPayloadLog.Describe(20231, Array.Empty<byte>()) == "" &&
            MagPayloadLog.RetailNoReplyLine(20231, 0, new byte[] { 0x36 }).EndsWith("length=1 payload=36", StringComparison.Ordinal),
            "Empty or one-byte payloads are described wrongly");
    }
}
