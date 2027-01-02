using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Net;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using System.Web;
using System.Xml.Linq;

namespace Server.Medius
{
    /// <summary>Loopback backend for the 1793 SVO HTTPS origin. Only public
    /// character counters. No credentials, session grants or write operations.</summary>
    public sealed class MagCareerEndpoint
    {
        const string Digest = "f94dc1c71197bfc43c4a4ff98629cb9e97ac34f8f645bc6d1d6a000f0885ca87";
        readonly HttpListener _listener = new();
        readonly LocalCharacterStore _store;
        readonly IReadOnlyDictionary<byte, string> _labels;
        readonly Action<string> _log;

        MagCareerEndpoint(ushort port, LocalCharacterStore store, byte[] labels, Action<string> log)
        {
            _listener.Prefixes.Add($"http://127.0.0.1:{port}/");
            _store = store;
            _labels = JsonSerializer.Deserialize<Dictionary<byte, string>>(labels);
            _log = log;
        }

        internal static void StartConfigured(Action<string> log)
        {
            string path = Environment.GetEnvironmentVariable("MAG_CAREER_LABELS_212");
            string port = Environment.GetEnvironmentVariable("MAG_CAREER_PORT_212");
            if (path == null && port == null) return;
            if (!Program.CareerStatisticsEnabled || Program.Settings.EnableMagPluginAdapter ||
                !ushort.TryParse(port, NumberStyles.None, CultureInfo.InvariantCulture, out ushort number) || number == 0 ||
                string.IsNullOrWhiteSpace(path) || !Path.IsPathFullyQualified(path))
                throw new InvalidDataException("MAG_CAREER_PORT_212 and absolute MAG_CAREER_LABELS_212 require enabled main Medius statistics.");
            if (new FileInfo(path).Length != 3560) throw new InvalidDataException("Wrong 2.12 career label file length.");
            byte[] labels = File.ReadAllBytes(path);
            if (!Digest.Equals(Convert.ToHexString(SHA256.HashData(labels)), StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("Wrong 2.12 career label digest.");
            var endpoint = new MagCareerEndpoint(number, Program.CreateCharacterStore(), labels, log);
            endpoint._listener.Start();
            log($"MAG career statistics listening on loopback port {number}");
            _ = endpoint.Serve();
        }

        // The account parser descends two elements, finds each stat by the SVO
        // key, then reads decimal text. No invented percentile or missing value.
        public static string Render(StoredCharacter character, IReadOnlyDictionary<byte, string> labels)
        {
            var totals = character.CareerStatistics ?? new();
            if (character.Experience is int xp) totals[1] = xp;
            var rows = labels.Where(pair => totals.ContainsKey(pair.Key)).Select(pair =>
                new XElement("stat", new XAttribute("name", pair.Value), Math.Min(int.MaxValue, totals[pair.Key])));
            return new XElement("xml", new XElement("stats", rows)).ToString(SaveOptions.DisableFormatting);
        }

        async Task Serve()
        {
            // Serialize reads and cap both the form and time spent with one client.
            while (_listener.IsListening)
            {
                HttpListenerContext context;
                try { context = await _listener.GetContextAsync(); }
                catch (ObjectDisposedException) { return; }
                catch (HttpListenerException) when (!_listener.IsListening) { return; }
                catch (HttpListenerException error)
                {
                    _log($"MAG career statistics accept failed code={error.ErrorCode}");
                    await Task.Delay(250);
                    continue;
                }
                using var response = context.Response;
                using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
                try
                {
                    var request = context.Request;
                    if (request.HttpMethod is not ("GET" or "POST") || request.ContentLength64 > 8192 ||
                        (request.HasEntityBody && request.ContentLength64 < 0))
                    { response.StatusCode = 400; continue; }
                    var fields = HttpUtility.ParseQueryString(request.Url.Query);
                    if (request.ContentLength64 > 0 &&
                        request.ContentType?.StartsWith("application/x-www-form-urlencoded", StringComparison.OrdinalIgnoreCase) == true)
                    {
                        var form = new byte[request.ContentLength64];
                        await request.InputStream.ReadExactlyAsync(form, timeout.Token);
                        fields.Add(HttpUtility.ParseQueryString(Encoding.UTF8.GetString(form)));
                    }
                    bool Id(string key, out uint id) =>
                        uint.TryParse(fields[key], NumberStyles.None, CultureInfo.InvariantCulture, out id) && id > 0;
                    string xml;
                    switch (request.Url.AbsolutePath)
                    {
                        case "/account/SP_Login_Submit_MAG.do":
                            // This is only presence confirmation for a public read service.
                            // Never issue an MLS or character-store credential from HTTP.
                            if (fields["applicationID"] != "20231" || !Id("MediusAccountID", out uint online) ||
                                !Program.MagLoginTickets.IsAccountOnline(online, DateTime.UtcNow))
                            { response.StatusCode = 403; continue; }
                            xml = $"<xml><account><accountID>{online}</accountID><status><message>acct_login_success</message></status></account></xml>";
                            break;
                        case "/account/Account_Logout.do":
                            xml = "<xml/>";
                            break;
                        case "/stats/Stats_CareerStatsByID.do":
                            if (!Id("PlayerID", out uint player) || fields["gameMode"] is not ("0" or "1"))
                            { response.StatusCode = 400; continue; }
                            var character = _store.ReadPublicCharacter(player);
                            if (character == null) { response.StatusCode = 404; continue; }
                            xml = Render(character, _labels);
                            _log($"MAG career statistics reply character={player} gameMode={fields["gameMode"]} bytes={Encoding.UTF8.GetByteCount(xml)}");
                            break;
                        default: response.StatusCode = 404; continue;
                    }
                    byte[] body = Encoding.UTF8.GetBytes(xml);
                    response.ContentType = "text/xml; charset=utf-8";
                    response.ContentLength64 = body.Length;
                    await response.OutputStream.WriteAsync(body, timeout.Token);
                }
                catch (Exception error)
                {
                    _log($"MAG career statistics request failed error={error.GetType().Name}");
                    response.Abort();
                }
            }
        }
    }
}
