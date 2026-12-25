using System;
using System.Security.Cryptography;
using RT.Models.MAG;

namespace Server.Medius
{
    /// <summary>
    /// Writes an unanswered client plugin payload into a log line without writing credentials.
    /// A client of any protocol may reach this server, including one this build does not speak
    /// (a 2.12 client, protocol 1793, pointed at a protocol 1740 server), so the rule is by
    /// default rather than by list alone:
    /// <list type="bullet">
    /// <item>Message IDs that carry a ticket or login in either protocol are written as
    /// <c>redacted(credential)</c>: nothing of the body, not even a digest.</item>
    /// <item>A 1793 session's Unlocks message (0x0257) is written as <c>redacted(identity)</c>: it
    /// ends with the console's OpenPSID and the player's SceNpId, so it gets no digest either.</item>
    /// <item>Messages this build parses in the session's own protocol (and the retail clan messages) keep their hex, as before,
    /// with a nonzero common RSA header zeroed, since those sixteen words are key material.</item>
    /// <item>Anything else up to <see cref="ClearBytes"/> keeps its hex; longer bodies are written
    /// as <c>redacted(unknown,hmac=...)</c>, a keyed digest that matches equal payloads within one
    /// process run but cannot be tested offline against guessed contents.</item>
    /// </list>
    /// Log lines carry the message ID and length beside this text.
    /// </summary>
    public static class MagPayloadLog
    {
        /// <summary>Unknown payloads up to this many bytes (ID included) are written in hex.</summary>
        public const int ClearBytes = 16;

        // Credential-bearing client message IDs. Protocol 1740: 0x0034 NP authenticate and 0x002e
        // account login (retail, app 20231); 0x0031 NP authenticate and 0x002b account login
        // (prototype, app 20230). Protocol 1793: 0x0036 NP authenticate (the portal/NP ticket) and
        // 0x0030 account login. The set is not split by application: 0x0030 is also 1740's
        // logout request, which this server answers, and a 1793 login must never parse as one.
        private static readonly ushort[] CredentialIds = { 0x002b, 0x002e, 0x0030, 0x0031, 0x0034, 0x0036 };
        private const int HeaderStart = 2, HeaderBytes = 64, DigestBytes = 8;
        private static readonly byte[] DigestKey = RandomNumberGenerator.GetBytes(32);

        /// <summary>The big-endian message ID in the first two bytes, or -1.</summary>
        public static int MessageId(byte[] payload) => payload != null && payload.Length >= 2 ? (payload[0] << 8) | payload[1] : -1;

        /// <summary>True when the ID carries a ticket or login credential in either protocol.</summary>
        public static bool IsCredentialMessage(int messageId) =>
            messageId >= 0 && messageId <= ushort.MaxValue && Array.IndexOf(CredentialIds, (ushort)messageId) >= 0;

        /// <summary>
        /// The loggable form of <paramref name="payload"/>; hex is cut after <paramref name="limit"/> bytes.
        /// <paramref name="protocol"/> is the session's pinned protocol: 1793 reads message IDs as 2.12
        /// does, anything else as the application's own earlier protocol.
        /// </summary>
        public static string Describe(int applicationId, byte[] payload, int limit = int.MaxValue, uint protocol = 0)
        {
            if (payload == null || payload.Length == 0) return "";
            int id = MessageId(payload);
            if (IsCredentialMessage(id)) return "redacted(credential)";
            bool retail212 = MagPayloadCapture.Applies(applicationId, protocol);
            if (retail212 && MagUnlocks212Codec.IsMessage(payload)) return "redacted(identity)";
            bool parsed = retail212
                ? MagMessageCodec.TryParseClientForProtocol(payload, applicationId, protocol, out var message)
                : MagMessageCodec.TryParseClientForApplication(payload, applicationId, out message);
            bool clan = retail212
                ? payload.Length >= 3 && id == MagClan212Codec.RequestMessageType
                : MagRetailClanCodec.TryReadClanType(payload, applicationId, out _);
            if (parsed || clan)
            {
                byte[] written = payload;
                bool masked = false;
                if (message is MagPluginClientMessage && payload.Length >= HeaderStart + HeaderBytes &&
                    Array.FindIndex(payload, HeaderStart, HeaderBytes, b => b != 0) >= 0)
                {
                    written = (byte[])payload.Clone();
                    Array.Clear(written, HeaderStart, HeaderBytes);
                    masked = true;
                }
                return Hex(written, limit) + (masked ? " (rsa-header-masked)" : "");
            }
            if (payload.Length <= ClearBytes) return Hex(payload, limit);
            byte[] digest = HMACSHA256.HashData(DigestKey, payload);
            return $"redacted(unknown,hmac={Convert.ToHexString(digest, 0, DigestBytes).ToLowerInvariant()})";
        }

        /// <summary>The retail MAPS/MAS line for a plugin message that got no reply.</summary>
        public static string RetailNoReplyLine(int applicationId, byte pluginId, byte[] payload, uint protocol = 0) =>
            $"RETAIL MAG no-reply app={applicationId} plugin={pluginId} appMessage=0x{MessageId(payload) & 0xffff:X4} " +
            $"length={payload?.Length ?? 0} payload={Describe(applicationId, payload, protocol: protocol)}";

        /// <summary>The MLS line for a plugin message refused before any handler.</summary>
        public static string MlsUnhandledLine(int applicationId, byte pluginId, byte[] payload, string reason, uint protocol = 0) =>
            $"MAG MLS unhandled plugin type={MessageId(payload) & 0xffff:X4} plugin={pluginId} bytes={payload?.Length ?? 0} " +
            $"reason={reason} head={Describe(applicationId, payload, 64, protocol)}";

        private static string Hex(byte[] payload, int limit) =>
            Convert.ToHexString(payload, 0, Math.Min(payload.Length, Math.Max(0, limit))).ToLowerInvariant() +
                (payload.Length > limit ? "..." : "");
    }
}
