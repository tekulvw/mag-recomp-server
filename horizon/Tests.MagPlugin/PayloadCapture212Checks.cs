using Newtonsoft.Json.Linq;
using RT.Models.MAG;
using Server.Medius;

// Synthetic payloads built in memory; no captures or game data.
internal static class PayloadCapture212Checks
{
    private static void Check(bool condition, string message)
    {
        if (!condition) throw new Exception(message);
    }

    // Keep timestamps as the written strings.
    private static JObject Parse(string line) =>
        Newtonsoft.Json.JsonConvert.DeserializeObject<JObject>(line, new Newtonsoft.Json.JsonSerializerSettings { DateParseHandling = Newtonsoft.Json.DateParseHandling.None });

    private static string TempDirectory()
    {
        string path = Path.Combine(Path.GetTempPath(), "mag-v212-capture-" + Guid.NewGuid().ToString("N"));
        return path;
    }

    public static void OffByDefault()
    {
        Check(MagPayloadCapture.FromEnvironment(_ => null, null) == null, "Unset capture variable enabled capture");
        Check(MagPayloadCapture.FromEnvironment(_ => "", null) == null, "Empty capture variable enabled capture");
        Check(MagPayloadCapture.FromEnvironment(_ => "   ", null) == null, "Blank capture variable enabled capture");
        Check(MagPayloadCapture.FromEnvironment(name => name == MagPayloadCapture.DirectoryVariable ? "/x" : null, _ => { }) != null,
            "Set capture variable left capture off");
        Check(Environment.GetEnvironmentVariable(MagPayloadCapture.DirectoryVariable) != null || MagPayloadCapture.Current == null,
            "Process capture is on without the variable");
        Check(MagPayloadCapture.Applies(20231, 1793), "1793 session not captured");
        Check(MagPayloadCapture.IsCredentialMessage(20231, 1793, 0x0036) && MagPayloadCapture.IsCredentialMessage(20231, 1793, 0x0030) &&
            !MagPayloadCapture.IsCredentialMessage(20231, 1793, 0x0002) && !MagPayloadCapture.IsCredentialMessage(20231, 1740, 0x0030),
            "1793 credential IDs misclassified");
        Check(!MagPayloadCapture.Applies(20231, 1740) && !MagPayloadCapture.Applies(20230, 1725) && !MagPayloadCapture.Applies(20230, 1793),
            "Non-1793 session captured");
    }

    public static void Redaction()
    {
        var at = new DateTime(2030, 1, 2, 3, 4, 5, DateTimeKind.Utc);
        // A 1793 NP ticket request serialized by the codec, and a raw 0x0036 of the observed size.
        var auth = new MagRetailNpAuthenticateRequest { FullTicketSize = 12, TicketChunkSize = 12, LastMessage = true };
        auth.TicketChunk = new byte[900];
        for (int i = 0; i < 12; i++) auth.TicketChunk[i] = (byte)(0xa0 + i);
        byte[] ticket = MagMessageCodec.SerializeForProtocol(auth, 20231, 1793);
        Check(ticket[0] == 0x00 && ticket[1] == 0x36, "Synthetic ticket did not use wire 0x0036");
        byte[] raw = new byte[975]; raw[1] = 0x36; raw[500] = 0x5a;
        foreach (var payload in new[] { ticket, raw })
        {
            var row = Parse(MagPayloadCapture.Line("mas", "c1", payload, "s", 1, at));
            Check(row.Value<bool>("redacted") && row["hex"] == null && row.Value<int>("length") == payload.Length &&
                row.Value<string>("msg") == "0x0036", "NP ticket was not redacted: " + row);
        }
        // Account login carries the RSA header and DNAS signature.
        byte[] login = new byte[108]; login[1] = 0x30; login[107] = 0x77;
        var loginRow = Parse(MagPayloadCapture.Line("mas", "c1", login, "s", 1, at));
        Check(loginRow.Value<bool>("redacted") && loginRow["hex"] == null, "Account login was not redacted");
        // Nonzero RSA words are zeroed in an otherwise recorded message that has the common header.
        var universeRequest = new MagRetailUniverseListRequest { TransactionId = 0x33000000 };
        universeRequest.RsaWords[0] = 0x11000000; universeRequest.RsaWords[15] = 0x22;
        byte[] universe = MagMessageCodec.SerializeForProtocol(universeRequest, 20231, 1793);
        var masked = Parse(MagPayloadCapture.Line("maps", "c2", universe, null, 0, at));
        string hex = masked.Value<string>("hex");
        Check(masked.Value<bool>("header_masked") && hex == "0039" + new string('0', 128) + "33" + new string('0', 6) &&
            !hex.Contains("11") && !hex.Contains("22"), "RSA header not masked: " + hex);
        Check(universe[2] == 0x11, "Masking changed the caller's payload");
        // A headerless or unknown message keeps its exact body, even where a header would sit.
        byte[] unknown = new byte[79]; unknown[1] = 0x57; unknown[3] = 0x05; unknown[11] = 1; unknown[15] = 2;
        var exact = Parse(MagPayloadCapture.Line("mls", "c4", unknown, null, 0, at));
        Check(exact["header_masked"] == null && exact.Value<string>("hex") == Convert.ToHexString(unknown).ToLowerInvariant(),
            "Headerless message body was masked: " + exact);
        // Unlocks (0x0257) keeps its lists and never its identity tail (synthetic OpenPSID + SceNpId here).
        byte[] tail = Enumerable.Repeat((byte)0xa5, 16).Concat(System.Text.Encoding.ASCII.GetBytes("synthetic-np-id").Concat(new byte[21])).ToArray();
        byte[] unlocks = MagUnlocks212Codec.Serialize(new[] { 0, 1, 2, 3, 4 }, true, Array.Empty<int>(), tail);
        Check(unlocks.Length == 79, "Synthetic unlocks shape");
        string unlocksLine = MagPayloadCapture.Line("mls", "c5", unlocks, null, 0, at);
        var listed = Parse(unlocksLine);
        Check(listed.Value<string>("hex") == "02570005" + "0000000000000001000000020000000300000004" + "800000" && listed.Value<int>("tail_redacted") == 52 &&
            listed["unlocks"]["owned"].ToObject<int[]>().SequenceEqual(new[] { 0, 1, 2, 3, 4 }) && listed["unlocks"].Value<bool>("flag") &&
            !listed["unlocks"]["title"].Any() && listed.Value<int>("length") == 79 && listed["redacted"] == null,
            "Unlocks lists not recorded: " + unlocksLine);
        Check(!unlocksLine.Contains("a5a5") && !unlocksLine.Contains("synthetic-np-id") && !unlocksLine.Contains(Convert.ToHexString(System.Text.Encoding.ASCII.GetBytes("synthetic")).ToLowerInvariant()),
            "Unlocks identity tail written");
        var unreadable = Parse(MagPayloadCapture.Line("mls", "c6", unlocks[..78], null, 0, at));
        Check(unreadable.Value<bool>("redacted") && unreadable["hex"] == null, "Unreadable unlocks written");
        // Zero headers and short messages are written unchanged.
        byte[] protocol = Convert.FromHexString("00020000070100000000");
        var plain = Parse(MagPayloadCapture.Line("mls", "c3", protocol, "Ready/inactive", 0, at));
        Check(plain.Value<string>("hex") == "00020000070100000000" && plain["header_masked"] == null && plain["redacted"] == null &&
            plain.Value<string>("ts") == "2030-01-02T03:04:05.0000000Z" && plain.Value<string>("role") == "mls" &&
            plain.Value<string>("session") == "c3" && plain.Value<string>("msg") == "0x0002" && plain.Value<int>("length") == 10 &&
            plain.Value<string>("state") == "Ready/inactive" && plain.Value<int>("replies") == 0, "Plain row fields wrong: " + plain);
        var routed = Parse(MagPayloadCapture.Line("mls", "c3", protocol, "gameplay-routed", -1, at));
        Check(routed["replies"] == null, "Unknown reply count was written");
    }

    public static void Files()
    {
        string directory = TempDirectory();
        try
        {
            var now = new DateTime(2030, 1, 2, 23, 59, 59, DateTimeKind.Utc);
            var warnings = new List<string>();
            var capture = new MagPayloadCapture(Path.Combine(directory, "nested"), warnings.Add, 1024, () => now);
            byte[] protocol = Convert.FromHexString("00020000070100000000");
            capture.Record("mls", "c1", protocol, "Ready", 0);
            byte[] ticket = new byte[975]; ticket[1] = 0x36; ticket[10] = 0xee;
            capture.Record("mls", "c1", ticket, "Ready", 0);
            capture.Record("mas", "c2", protocol, "ProtocolAcknowledged", 0);
            string mls = Path.Combine(directory, "nested", "v212-capture-mls-2030-01-02.jsonl");
            string mas = Path.Combine(directory, "nested", "v212-capture-mas-2030-01-02.jsonl");
            var lines = File.ReadAllLines(mls);
            Check(lines.Length == 2 && Parse(lines[0]).Value<string>("hex") == "00020000070100000000" &&
                Parse(lines[1]).Value<bool>("redacted") && !lines[1].Contains("ee"), "MLS capture file wrong");
            Check(File.ReadAllLines(mas).Length == 1, "MAS capture file wrong");
            // A new UTC day opens a new file.
            now = now.AddSeconds(2);
            capture.Record("mls", "c1", protocol, "Ready", 0);
            Check(File.ReadAllLines(Path.Combine(directory, "nested", "v212-capture-mls-2030-01-03.jsonl")).Length == 1, "Day rollover missing");
            // The size cap stops writing and warns once.
            for (int i = 0; i < 40; i++) capture.Record("mls", "c1", new byte[60], "Ready", 0);
            long size = new FileInfo(Path.Combine(directory, "nested", "v212-capture-mls-2030-01-03.jsonl")).Length;
            Check(size <= 1024 && warnings.Count == 1 && warnings[0].Contains("1024"), $"Cap not enforced: {size} bytes, {warnings.Count} warnings");
            Check(!capture.Disabled, "Cap disabled every role");
            capture.Record("mas", "c2", protocol, "s", 0);
            Check(File.ReadAllLines(Path.Combine(directory, "nested", "v212-capture-mas-2030-01-03.jsonl")).Length == 1, "Cap on one role stopped another");
        }
        finally { try { Directory.Delete(directory, true); } catch (IOException) { } }
    }

    public static void IoFailure()
    {
        string directory = TempDirectory();
        try
        {
            Directory.CreateDirectory(directory);
            string blocker = Path.Combine(directory, "file");
            File.WriteAllText(blocker, "x");
            var warnings = new List<string>();
            var capture = new MagPayloadCapture(blocker, warnings.Add);
            byte[] protocol = Convert.FromHexString("00020000070100000000");
            capture.Record("mas", "c1", protocol, "s", 0); // Must not throw.
            capture.Record("mas", "c1", protocol, "s", 0);
            Check(capture.Disabled && warnings.Count == 1 && warnings[0].Contains("disabled"), "IO failure did not disable once");
            var throwing = new MagPayloadCapture(blocker, _ => throw new InvalidOperationException("logger"));
            throwing.Record("mas", "c1", protocol, "s", 0);
            Check(throwing.Disabled, "Throwing logger escaped");
        }
        finally { try { Directory.Delete(directory, true); } catch (IOException) { } }
    }
}
