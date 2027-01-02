using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using System.Xml.Linq;

namespace Server.Medius
{
    /// <summary>Private HTTP backend for the operator's HTTPS proxy.</summary>
    public sealed class MagCareerEndpoint : IDisposable
    {
        const string Digest = "c32e0fbd7d88cc2b8741829881d669d37f816441bf8477ed38805132dbfb268e";
        const string Cookie = "MagCareer=";
        const int SessionLimit = 4096;
        sealed record Weapon(ushort? Item, string[] Names);
        sealed record Labels(Dictionary<byte, string> Characters, string[] Extras, Weapon[] Weapons);
        sealed record Session(string Account, long Expires);
        sealed record Reply(byte[] Body, string Cookie = null, bool Binary = false);
        static readonly Reply SignInRequired = new(Array.Empty<byte>());
        readonly Dictionary<string, Session> _sessions = new(StringComparer.Ordinal);
        readonly TcpListener _listener;
        readonly SemaphoreSlim _clients = new(16);
        readonly CancellationTokenSource _stop = new();
        readonly LocalCharacterStore _store;
        readonly Labels _labels;
        readonly Action<string> _log;
        readonly MagPortalTicketVerifier _verifier;
        readonly Func<StoredCharacter, byte[]> _awards;

        public MagCareerEndpoint(IPAddress bind, ushort port, LocalCharacterStore store, byte[] labels,
            MagPortalTicketVerifier verifier, Action<string> log, Func<StoredCharacter, byte[]> awards = null)
        {
            _listener = new TcpListener(bind, port);
            _store = store;
            _labels = JsonSerializer.Deserialize<Labels>(labels, new JsonSerializerOptions { PropertyNamingPolicy = JsonNamingPolicy.CamelCase });
            _log = log;
            _verifier = verifier ?? throw new ArgumentNullException(nameof(verifier));
            _awards = awards;
        }

        internal static void StartConfigured(Action<string> log, Func<StoredCharacter, byte[]> awards = null)
        {
            string path = Environment.GetEnvironmentVariable("MAG_CAREER_LABELS_212");
            string port = Environment.GetEnvironmentVariable("MAG_CAREER_PORT_212");
            string bind = Environment.GetEnvironmentVariable("MAG_CAREER_BIND_212");
            if (path == null && port == null && bind == null) return;
            if (!Program.CareerStatisticsEnabled || Program.Settings.EnableMagPluginAdapter ||
                Program.Settings.MagApplicationId != 20231 || Program.Settings.MagProtocolVersion != 1793 ||
                !ushort.TryParse(port, NumberStyles.None, CultureInfo.InvariantCulture, out ushort number) || number == 0 ||
                !IPAddress.TryParse(bind ?? "127.0.0.1", out var address) ||
                string.IsNullOrWhiteSpace(path) || !Path.IsPathFullyQualified(path))
                throw new InvalidDataException("Check MAG_CAREER_BIND_212, MAG_CAREER_PORT_212 and absolute MAG_CAREER_LABELS_212 on enabled main Medius.");
            var settings = Program.PortalTickets?.Settings ?? throw new InvalidDataException("Career downloads require MAG_PORTAL_TICKETS=required.");
            if (new FileInfo(path).Length != 15686) throw new InvalidDataException("Wrong 2.12 career label file length.");
            byte[] labels = File.ReadAllBytes(path);
            if (!Digest.Equals(Convert.ToHexString(SHA256.HashData(labels)), StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("Wrong 2.12 career label digest.");
            var endpoint = new MagCareerEndpoint(address, number, Program.CreateCharacterStore(), labels,
                new MagPortalTicketVerifier(settings.Keys, settings.Audience), log, awards);
            endpoint.Start();
            log($"MAG career statistics listening on {address} port {number}");
        }

        public int Start()
        {
            _listener.Start(16);
            _ = Serve();
            return ((IPEndPoint)_listener.LocalEndpoint).Port;
        }

        public void Dispose()
        {
            _stop.Cancel();
            _listener.Stop();
            lock (_sessions) _sessions.Clear();
        }

        static XElement Stat(string name, long value) =>
            new("stat", new XAttribute("name", name), Math.Min(int.MaxValue, value));
        static string Xml(IEnumerable<XElement> fields) =>
            new XElement("xml", new XElement("stats", fields)).ToString(SaveOptions.DisableFormatting);

        public static string Render(StoredCharacter character, IReadOnlyDictionary<byte, string> labels, string[] extras = null)
        {
            var totals = character.CareerStatistics ?? new();
            if (character.Experience is int xp) totals[1] = xp;
            return Xml(labels.Select(p => Stat(p.Value, totals.GetValueOrDefault(p.Key)))
                .Concat((extras ?? Array.Empty<string>()).Select(label => Stat(label, 0))));
        }

        IEnumerable<XElement> Weapons(StoredCharacter character)
        {
            foreach (var weapon in _labels.Weapons)
            {
                long[] row = weapon.Item is ushort item ? character.Career?.Weapons.GetValueOrDefault(item) : null;
                for (int i = 0; i < 3; i++) yield return Stat(weapon.Names[i], row?[i] ?? 0);
                long accuracy = row == null || row[1] == 0 ? 0 : (long)Math.Min(100m, 100m * row[2] / row[1]);
                yield return Stat(weapon.Names[3], accuracy);
            }
        }

        Reply Login(byte[] body, long now)
        {
            // Reuse the lobby's signature, audience, time and identity checks.
            // A retry is not a new MAS session and spends no nonce use.
            if (_verifier.Verify(body, now, out var ticket) != MagPortalTicketReason.Accepted) return null;
            string account = ticket.PlayerName.ToLowerInvariant();
            if (!MagDevelopmentAccountPolicy.ValidAccount(account)) return null;
            long expires = Math.Min(now + 3600, ticket.ExpiresAt);
            string token = Convert.ToHexString(RandomNumberGenerator.GetBytes(32));
            lock (_sessions)
            {
                if (_sessions.Count >= SessionLimit)
                    foreach (var key in _sessions.Where(p => p.Value.Expires <= now).Select(p => p.Key).ToArray())
                        _sessions.Remove(key);
                if (_sessions.Count >= SessionLimit) return null;
                _sessions.Add(token, new Session(account, expires));
            }
            string xml = $"<xml><account><accountID>{ticket.AccountId}</accountID><status><message>acct_login_success</message></status></account></xml>";
            string expiry = DateTimeOffset.FromUnixTimeSeconds(expires).ToString("R", CultureInfo.InvariantCulture);
            return new Reply(Encoding.UTF8.GetBytes(xml), $"{Cookie}{token}; Path=/; Expires={expiry}; HttpOnly; Secure");
        }

        Reply Route(string method, string target, string cookie, byte[] body)
        {
            long now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
            var parts = target.Split('?', 2);
            string path = parts[0].StartsWith("/svo/", StringComparison.Ordinal) ? parts[0][4..] : parts[0];
            if (path == "/account/SP_Login_Submit_MAG.do")
                return method == "POST" && parts.Length == 1 ? Login(body, now) : null;
            if (body.Length != 0 || path is not ("/stats/Stats_CareerStatsByID.do" or
                "/stats/Stats_BinaryStatsDownload_Submit.do" or "/account/Account_Logout.do")) return null;
            // The client retries sign-in once on 401, including after a service restart.
            if (cookie == null) return SignInRequired;
            var values = cookie.Split(';').Select(x => x.Trim()).Where(x => x.StartsWith(Cookie, StringComparison.Ordinal)).ToArray();
            if (values.Length != 1) return SignInRequired;
            string token = values[0][Cookie.Length..];
            Session session;
            lock (_sessions)
            {
                if (!_sessions.TryGetValue(token, out session) || session.Expires <= now) return SignInRequired;
                if (path == "/account/Account_Logout.do" && parts.Length == 1 && method is "GET" or "POST")
                {
                    _sessions.Remove(token);
                    return new Reply("<xml/>"u8.ToArray());
                }
            }
            if (method != "GET" || parts.Length != 2) return null;
            var query = new Dictionary<string, uint>(StringComparer.Ordinal);
            foreach (string pair in parts[1].Split('&'))
            {
                var field = pair.Split('=', 2);
                if (field.Length != 2 || field[0] is not ("PlayerID" or "accountID" or "clanID" or "gameMode" or "blobType") ||
                    field[1].Length > 10 || !uint.TryParse(field[1], NumberStyles.None, CultureInfo.InvariantCulture, out uint value) ||
                    !query.TryAdd(field[0], value)) return null;
            }
            if (!query.TryGetValue("gameMode", out uint mode)) return null;
            bool binary = path == "/stats/Stats_BinaryStatsDownload_Submit.do";
            if (binary)
            {
                if (_awards == null || query.Count != 3 || mode != 0 || query.GetValueOrDefault("blobType") != 1) return null;
            }
            else if (path != "/stats/Stats_CareerStatsByID.do" || query.Count != 2 || mode > 7) return null;
            uint id = query.GetValueOrDefault(binary ? "accountID" : "PlayerID");
            if (id == 0 || _store.ReadCareer(session.Account, id) is not { Deleted: false } character) return null;
            if (binary) return _awards(character) is byte[] bytes ? new Reply(bytes, Binary: true) : null;
            string xml = mode < 2 ? Render(character, _labels.Characters, _labels.Extras) : Xml(Weapons(character));
            var reply = new Reply(Encoding.UTF8.GetBytes(xml));
            _log($"MAG career statistics reply gameMode={mode} bytes={reply.Body.Length}");
            return reply;
        }

        async Task Serve()
        {
            while (!_stop.IsCancellationRequested)
            {
                try
                {
                    var client = await _listener.AcceptTcpClientAsync(_stop.Token);
                    if (!_clients.Wait(0)) { client.Dispose(); continue; }
                    _ = Task.Run(() => Handle(client));
                }
                catch (Exception) when (_stop.IsCancellationRequested) { return; }
                catch (SocketException error)
                {
                    _log($"MAG career statistics accept failed code={error.ErrorCode}");
                    await Task.Delay(250);
                }
            }
        }

        // One origin-form HTTP/1.x request per connection. Binding the socket
        // directly lets the reverse proxy preserve Host without a wildcard bind.
        async Task Handle(TcpClient client)
        {
            using var deadline = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token);
            deadline.CancelAfter(TimeSpan.FromSeconds(5));
            using var abort = deadline.Token.Register(client.Dispose);
            try
            {
                using var stream = client.GetStream();
                var reply = await ReadRequest(stream, deadline.Token);
                string status = reply == null ? "404 Not Found" : ReferenceEquals(reply, SignInRequired) ? "401 Unauthorized" : "200 OK";
                string type = reply?.Binary == true ? "application/octet-stream" : "text/xml; charset=utf-8";
                string cookie = reply?.Cookie == null ? "" : $"Set-Cookie: {reply.Cookie}\r\n";
                byte[] data = reply?.Body ?? Array.Empty<byte>();
                string header = $"HTTP/1.0 {status}\r\nConnection: close\r\nCache-Control: no-store\r\n{cookie}Content-Type: {type}\r\nContent-Length: {data.Length}\r\n\r\n";
                await stream.WriteAsync(Encoding.ASCII.GetBytes(header), deadline.Token);
                await stream.WriteAsync(data, deadline.Token);
            }
            catch (Exception error) { _log($"MAG career statistics request failed error={error.GetType().Name}"); }
            finally { client.Dispose(); _clients.Release(); }
        }

        async Task<Reply> ReadRequest(NetworkStream stream, CancellationToken cancel)
        {
            var buffer = new byte[8192];
            int end = -1, used = 0;
            while (end < 0)
            {
                if (used == buffer.Length) return null;
                int read = await stream.ReadAsync(buffer.AsMemory(used), cancel);
                if (read == 0) return null;
                used += read;
                end = buffer.AsSpan(0, used).IndexOf("\r\n\r\n"u8);
            }
            string[] lines = Encoding.ASCII.GetString(buffer, 0, end).Split("\r\n");
            string[] first = lines[0].Split(' ');
            if (first.Length != 3 || first[2] is not ("HTTP/1.0" or "HTTP/1.1")) return null;
            var headers = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            foreach (string line in lines.Skip(1))
            {
                int index = line.IndexOf(':');
                if (index <= 0 || !line[..index].All(c => char.IsAsciiLetterOrDigit(c) || c == '-') ||
                    !headers.TryAdd(line[..index], line[(index + 1)..].Trim())) return null;
            }
            if (headers.ContainsKey("Transfer-Encoding") ||
                !int.TryParse(headers.GetValueOrDefault("Content-Length", "0"), NumberStyles.None, CultureInfo.InvariantCulture, out int size) ||
                size > 256 || used - end - 4 > size) return null;
            byte[] body = new byte[size];
            int received = used - end - 4;
            buffer.AsSpan(end + 4, received).CopyTo(body);
            await stream.ReadExactlyAsync(body.AsMemory(received), cancel);
            return Route(first[0], first[1], headers.GetValueOrDefault("Cookie"), body);
        }
    }
}
