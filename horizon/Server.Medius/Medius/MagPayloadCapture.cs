using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Text.Json;
using RT.Models.MAG;

namespace Server.Medius
{
    /// <summary>
    /// Opt-in diagnostic record of the client messages a protocol 1793 (app 20231) session receives
    /// on MAPS, MAS and MLS. <c>MAG_V212_PAYLOAD_CAPTURE_DIR</c> unset or empty leaves
    /// <see cref="Current"/> null, so call sites cost one null check and nothing is written.
    /// Each role appends JSON Lines to <c>v212-capture-&lt;role&gt;-&lt;UTC date&gt;.jsonl</c>.
    /// Credential-bearing messages are written as length only, the common sixteen-word
    /// RSA header is zeroed whenever it is not already zero, and the Unlocks message (0x0257)
    /// is written without its console and player identity tail. An IO failure disables the capture
    /// and never reaches the request path.
    /// </summary>
    public sealed class MagPayloadCapture
    {
        public const string DirectoryVariable = "MAG_V212_PAYLOAD_CAPTURE_DIR";
        public const long DefaultMaximumFileBytes = 64L * 1024 * 1024;
        // 1793 wire IDs whose bodies carry bearer credentials: the NP ticket (0x0036) and the
        // account login (0x0030), whose RSA header and DNAS signature are credential material.
        private static readonly ushort[] RedactedWireIds = { 0x0036, 0x0030 };
        private const int HeaderStart = 2, HeaderBytes = 64;

        public static MagPayloadCapture Current { get; } = FromEnvironment(Environment.GetEnvironmentVariable, null);

        private readonly string _directory;
        private readonly long _maximumFileBytes;
        private readonly Action<string> _warn;
        private readonly Func<DateTime> _clock;
        private readonly object _gate = new object();
        private readonly Dictionary<string, (StreamWriter Writer, long Bytes, bool Full)> _files = new();
        private bool _disabled;

        public MagPayloadCapture(string directory, Action<string> warn, long maximumFileBytes = DefaultMaximumFileBytes, Func<DateTime> clock = null)
        {
            if (string.IsNullOrWhiteSpace(directory)) throw new ArgumentException("A capture directory is required.", nameof(directory));
            _directory = directory; _warn = warn ?? (_ => { }); _maximumFileBytes = maximumFileBytes; _clock = clock ?? (() => DateTime.UtcNow);
        }

        /// <summary>Null (off) unless the variable names a directory.</summary>
        public static MagPayloadCapture FromEnvironment(Func<string, string> environment, Action<string> warn)
        {
            string directory = environment(DirectoryVariable);
            if (string.IsNullOrWhiteSpace(directory)) return null;
            warn ??= message => DotNetty.Common.Internal.Logging.InternalLoggerFactory.GetInstance<MagPayloadCapture>().Warn(message);
            return new MagPayloadCapture(directory.Trim(), warn);
        }

        public bool Disabled { get { lock (_gate) return _disabled; } }

        /// <summary>Only sessions pinned to app 20231 / protocol 1793 are recorded.</summary>
        public static bool Applies(int applicationId, uint protocol) => applicationId == 20231 && protocol == 1793;

        /// <summary>A 1793 wire ID whose body carries a ticket or login credential.</summary>
        public static bool IsCredentialMessage(int applicationId, uint protocol, int wire) =>
            Applies(applicationId, protocol) && wire >= 0 && Array.IndexOf(RedactedWireIds, (ushort)wire) >= 0;

        /// <summary>Appends one line; never throws.</summary>
        public void Record(string role, string sessionId, byte[] payload, string state, int replies)
        {
            try
            {
                string line = Line(role, sessionId, payload, state, replies, _clock());
                lock (_gate)
                {
                    if (_disabled) return;
                    string name = $"v212-capture-{role}-{_clock():yyyy-MM-dd}.jsonl";
                    if (!_files.TryGetValue(name, out var file))
                    {
                        // A new UTC day closes the role's previous file.
                        string prefix = $"v212-capture-{role}-";
                        foreach (var key in new List<string>(_files.Keys))
                            if (key.StartsWith(prefix, StringComparison.Ordinal)) { _files[key].Writer.Dispose(); _files.Remove(key); }
                        Directory.CreateDirectory(_directory);
                        string path = Path.Combine(_directory, name);
                        var stream = new FileStream(path, FileMode.Append, FileAccess.Write, FileShare.ReadWrite);
                        file = (new StreamWriter(stream, new UTF8Encoding(false)) { AutoFlush = true }, stream.Length, false);
                    }
                    if (file.Full) return;
                    long bytes = Encoding.UTF8.GetByteCount(line) + 1;
                    if (file.Bytes + bytes > _maximumFileBytes)
                    {
                        _warn($"MAG 2.12 payload capture {name} reached {_maximumFileBytes} bytes; further {role} messages today are not recorded.");
                        file.Writer.Dispose();
                        _files[name] = (file.Writer, file.Bytes, true);
                        return;
                    }
                    file.Writer.Write(line); file.Writer.Write('\n');
                    _files[name] = (file.Writer, file.Bytes + bytes, false);
                }
            }
            catch (Exception e)
            {
                lock (_gate)
                {
                    if (_disabled) return;
                    _disabled = true;
                    foreach (var file in _files.Values) { try { file.Writer.Dispose(); } catch (Exception) { } }
                    _files.Clear();
                }
                try { _warn($"MAG 2.12 payload capture disabled after {e.GetType().Name}: {e.Message}"); } catch (Exception) { }
            }
        }

        /// <summary>The JSON line for one message (no trailing newline).</summary>
        public static string Line(string role, string sessionId, byte[] payload, string state, int replies, DateTime timestamp)
        {
            payload ??= Array.Empty<byte>();
            int wire = payload.Length >= 2 ? (payload[0] << 8) | payload[1] : -1;
            var row = new Dictionary<string, object>
            {
                ["ts"] = timestamp.ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ss.fffffffZ"),
                ["role"] = role,
                ["session"] = sessionId,
                ["msg"] = wire < 0 ? null : $"0x{wire:x4}",
                ["length"] = payload.Length
            };
            if (Redacted(payload, wire)) row["redacted"] = true;
            else if (wire == MagUnlocks212Codec.MessageType)
            {
                // Unlocks ends with the console's OpenPSID and the player's SceNpId: only the lists
                // before them are written, and from the parsed fields: the tail starts inside the last list
                // byte. A message that does not parse is written as length only.
                if (MagUnlocks212Codec.TryParse(payload, out var lists))
                {
                    row["hex"] = Convert.ToHexString(lists.ToPrefix()).ToLowerInvariant();
                    row["unlocks"] = new Dictionary<string, object> { ["owned"] = lists.Owned, ["flag"] = lists.Flag, ["title"] = lists.Title };
                    row["tail_redacted"] = MagUnlocks212Codec.IdentityTailBytes;
                }
                else row["redacted"] = true;
            }
            else
            {
                byte[] written = payload;
                if (HasNonzeroHeader(payload))
                {
                    written = (byte[])payload.Clone();
                    Array.Clear(written, HeaderStart, HeaderBytes);
                    row["header_masked"] = true;
                }
                row["hex"] = Convert.ToHexString(written).ToLowerInvariant();
            }
            if (state != null) row["state"] = state;
            if (replies >= 0) row["replies"] = replies;
            return JsonSerializer.Serialize(row);
        }

        private static bool Redacted(byte[] payload, int wire)
        {
            if (wire < 0) return false;
            if (Array.IndexOf(RedactedWireIds, (ushort)wire) >= 0) return true;
            // Defence in depth: whatever the ID, a payload that reads as a ticket or login is redacted.
            return MagMessageCodec.TryParseForProtocol(payload, 20231, 1793, out var message) &&
                (message is MagNpAuthenticateRequest || message is MagAccountLoginRequest);
        }

        // Messages that the 1793 codec reads with the common header start with sixteen RSA words.
        // Zero words carry nothing; nonzero ones are treated as key material. Other messages (unknown
        // or headerless types) are written exactly, since bytes 2..65 are their body.
        private static bool HasNonzeroHeader(byte[] payload)
        {
            if (payload.Length < HeaderStart + HeaderBytes) return false;
            if (!MagMessageCodec.TryParseForProtocol(payload, 20231, 1793, out var message) || message is not MagPluginClientMessage) return false;
            for (int i = HeaderStart; i < HeaderStart + HeaderBytes; i++) if (payload[i] != 0) return true;
            return false;
        }
    }
}
