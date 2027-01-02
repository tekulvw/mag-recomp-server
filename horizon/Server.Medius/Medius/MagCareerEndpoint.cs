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
        sealed record Request(string Method, string Target, string Cookie, byte[] Body);
        sealed record Reply(byte[] Body, string Cookie = null, bool Binary = false);
        static readonly Reply Unavailable = new(Array.Empty<byte>());
        static readonly Reply SignInRequired = new(Array.Empty<byte>());
        readonly OrderedDictionary<string, Session> _sessions = new(StringComparer.Ordinal);
        readonly TcpListener _listener;
        readonly SemaphoreSlim _anonymous = new(8);
        readonly SemaphoreSlim _signedIn = new(16);
        readonly SemaphoreSlim _logins = new(8);
        readonly SemaphoreSlim _loginCapacity = new(40);
        sealed class AccountRequests
        {
            public readonly SemaphoreSlim Running = new(2);
            public int Count;
        }
        readonly Dictionary<string, AccountRequests> _accounts = new(StringComparer.Ordinal);
        int _signedInCount;
        long _nextFailureLog;
        readonly long[] _nextReplyLog = new long[8];
        readonly List<(IPAddress Peer, CancellationTokenSource Deadline)> _reading = new();
        readonly CancellationTokenSource _stop = new();
        readonly LocalCharacterStore _store;
        readonly Labels _labels;
        readonly TimeProvider _clock;
        readonly object _populationLock = new();
        CareerPercentiles _percentiles;
        long _published;
        string _failure;
        int _skipped;
        readonly Action<string> _log;
        readonly MagPortalTicketVerifier _verifier;
        readonly Func<StoredCharacter, byte[]> _awards;

        public MagCareerEndpoint(IPAddress bind, ushort port, LocalCharacterStore store, byte[] labels,
            MagPortalTicketVerifier verifier, Action<string> log, Func<StoredCharacter, byte[]> awards = null,
            TimeProvider timeProvider = null)
        {
            _clock = timeProvider ?? TimeProvider.System;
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
            _listener.Start(128);
            if (_store?.CareerStatisticsEnabled == true) _ = Task.Run(RefreshPercentiles);
            _ = Serve();
            return ((IPEndPoint)_listener.LocalEndpoint).Port;
        }

        public void Dispose()
        {
            _stop.Cancel();
            _listener.Stop();
            lock (_sessions) _sessions.Clear();
        }

        async Task RefreshPercentiles()
        {
            int retrySeconds = 15;
            while (!_stop.IsCancellationRequested)
            {
                TimeSpan delay;
                try
                {
                    using var deadline = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token);
                    deadline.CancelAfter(TimeSpan.FromSeconds(75));
                    var (snapshot, skipped) = await BuildPercentiles(deadline.Token);
                    lock (_populationLock)
                    {
                        _percentiles = snapshot;
                        _published = _clock.GetTimestamp();
                        _failure = null;
                    }
                    if (skipped != _skipped)
                    {
                        _skipped = skipped;
                        _log($"MAG career percentiles skipped rows={skipped}");
                    }
                    _log($"MAG career percentiles ready characters={snapshot.Count}");
                    retrySeconds = 15;
                    delay = TimeSpan.FromMinutes(10);
                }
                catch (Exception) when (_stop.IsCancellationRequested) { return; }
                catch (Exception error)
                {
                    CurrentPercentiles(error is CareerPercentiles.CapacityException ? "capacity" : error.GetType().Name);
                    delay = TimeSpan.FromSeconds(retrySeconds);
                    retrySeconds = Math.Min(120, retrySeconds * 2);
                }
                await Task.Delay(delay, _clock, _stop.Token);
            }
        }

        async Task<(CareerPercentiles Snapshot, int Skipped)> BuildPercentiles(CancellationToken cancel)
        {
            var builder = new CareerPercentiles.Builder();
            int skipped = await _store.ReadPercentilePopulationAsync(character =>
            {
                var totals = Totals(character);
                if (character.Experience > 0 || totals.GetValueOrDefault((byte)89) > 0)
                    builder.Add(character.Id, Characters(totals, _labels.Characters).Concat(Weapons(character)));
            }, cancel);
            return (builder.Build(cancel), skipped);
        }

        CareerPercentiles CurrentPercentiles(string reason = null)
        {
            lock (_populationLock)
            {
                if (_percentiles != null && _clock.GetElapsedTime(_published) >= TimeSpan.FromHours(1))
                {
                    _percentiles = null;
                    reason ??= "expired";
                }
                // A page can report pending only before the first result.
                if (reason == null && _percentiles == null && _failure == null) reason = "pending";
                if (reason != null)
                {
                    string status = $"reason={reason} fallback={(_percentiles == null ? "0" : "last-good")}";
                    if (status != _failure) _log($"MAG career percentiles unavailable {status}");
                    _failure = status;
                }
                return _percentiles;
            }
        }

        static int Display(long value) => (int)Math.Min(int.MaxValue, value);

        static string Xml(uint id, IEnumerable<CareerField> fields, CareerPercentiles percentiles) =>
            new XElement("xml", new XElement("stats", fields.Select(field => new XElement("stat",
                new XAttribute("name", field.Name),
                new XAttribute("percentile", percentiles?.Compare(id, field) ?? 0),
                field.Value)))).ToString(SaveOptions.DisableFormatting);

        static Dictionary<byte, long> Totals(StoredCharacter character)
        {
            var totals = character.CareerStatistics ?? new();
            if (character.Experience is int xp) totals[1] = xp;
            return totals;
        }

        static IEnumerable<CareerField> Characters(Dictionary<byte, long> totals, IReadOnlyDictionary<byte, string> labels)
        {
            foreach (var (id, name) in labels)
            {
                if (id == 32)
                {
                    var ratio = new KillDeathRatio(totals.GetValueOrDefault((byte)14), totals.GetValueOrDefault((byte)16));
                    yield return new(name, ratio.WireValue, ratio);
                }
                else yield return new(name, Display(totals.GetValueOrDefault(id)));
            }
        }

        public static string Render(StoredCharacter character, IReadOnlyDictionary<byte, string> labels, string[] extras = null) =>
            Render(character, labels, extras, null);

        static string Render(StoredCharacter character, IReadOnlyDictionary<byte, string> labels, string[] extras,
            CareerPercentiles percentiles) =>
            Xml(character.Id, Characters(Totals(character), labels)
                .Concat((extras ?? Array.Empty<string>()).Select(label => new CareerField(label, 0))), percentiles);

        IEnumerable<CareerField> Weapons(StoredCharacter character)
        {
            foreach (var weapon in _labels.Weapons)
            {
                long[] row = weapon.Item is ushort item ? character.Career?.Weapons.GetValueOrDefault(item) : null;
                for (int i = 0; i < 3; i++) yield return new(weapon.Names[i], Display(row?[i] ?? 0));
                // The 2.12 percentage formatter multiplies the fraction by 100.
                int accuracy = row == null || row[1] == 0 ? 0 : (int)Int128.Min(10000, (Int128)10000 * row[2] / row[1]);
                yield return new(weapon.Names[3], accuracy);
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
                // Insertion order, including logins within the same second.
                var owned = _sessions.Where(p => p.Value.Account == account).Select(p => p.Key).ToArray();
                if (owned.Length >= 4) _sessions.Remove(owned[0]);
                if (_sessions.Count >= SessionLimit)
                {
                    string expired = _sessions.FirstOrDefault(p => p.Value.Expires <= now).Key;
                    if (expired != null) _sessions.Remove(expired);
                    else _sessions.RemoveAt(0);
                }
                _sessions.Add(token, new Session(account, expires));
            }
            string xml = $"<xml><account><accountID>{ticket.AccountId}</accountID><status><message>acct_login_success</message></status></account></xml>";
            string expiry = DateTimeOffset.FromUnixTimeSeconds(expires).ToString("R", CultureInfo.InvariantCulture);
            return new Reply(Encoding.UTF8.GetBytes(xml), $"{Cookie}{token}; Path=/; Expires={expiry}; HttpOnly; Secure");
        }

        Session Authenticate(string cookie, out string token)
        {
            token = null;
            if (cookie == null) return null;
            var values = cookie.Split(';').Select(x => x.Trim()).Where(x => x.StartsWith(Cookie, StringComparison.Ordinal)).ToArray();
            if (values.Length != 1) return null;
            token = values[0][Cookie.Length..];
            lock (_sessions)
                return _sessions.TryGetValue(token, out var session) && session.Expires > DateTimeOffset.UtcNow.ToUnixTimeSeconds()
                    ? session : null;
        }

        async Task<Reply> Route(Request request, Session session, string token)
        {
            var (method, target, _, body) = request;
            var parts = target.Split('?', 2);
            string path = parts[0].StartsWith("/svo/", StringComparison.Ordinal) ? parts[0][4..] : parts[0];
            if (path == "/account/SP_Login_Submit_MAG.do")
                return method == "POST" && parts.Length == 1 ? Login(body, DateTimeOffset.UtcNow.ToUnixTimeSeconds()) : null;
            if (body.Length != 0 || path is not ("/stats/Stats_CareerStatsByID.do" or
                "/stats/Stats_BinaryStatsDownload_Submit.do" or "/account/Account_Logout.do")) return null;
            if (session == null) return SignInRequired;
            if (path == "/account/Account_Logout.do" && parts.Length == 1 && method is "GET" or "POST")
            {
                lock (_sessions) _sessions.Remove(token);
                return new Reply("<xml/>"u8.ToArray());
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
            if (id == 0) return null;
            using var read = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token);
            read.CancelAfter(TimeSpan.FromMilliseconds(750));
            try
            {
                // Don't hold the HTTP slot while the driver finishes cancellation.
                var character = await _store.ReadCareerAsync(session.Account, id, binary, read.Token).WaitAsync(read.Token);
                if (character is not { Deleted: false }) return null;
                if (binary) return _awards(character) is byte[] bytes ? new Reply(bytes, Binary: true) : null;
                var percentiles = CurrentPercentiles();
                string xml = mode < 2 ? Render(character, _labels.Characters, _labels.Extras, percentiles)
                    : Xml(id, Weapons(character), percentiles);
                var reply = new Reply(Encoding.UTF8.GetBytes(xml));
                if (ShouldLog(ref _nextReplyLog[mode]))
                    _log($"MAG career statistics reply gameMode={mode} bytes={reply.Body.Length}");
                return reply;
            }
            catch (Exception error)
            {
                if (ShouldLog(ref _nextFailureLog))
                    _log($"MAG career statistics read unavailable error={error.GetType().Name}");
                return Unavailable;
            }
        }

        static bool ShouldLog(ref long next)
        {
            long now = Environment.TickCount64;
            long previous = Volatile.Read(ref next);
            return now >= previous && Interlocked.CompareExchange(ref next, now + 5000, previous) == previous;
        }

        async Task Serve()
        {
            while (!_stop.IsCancellationRequested)
            {
                try
                {
                    var client = await _listener.AcceptTcpClientAsync(_stop.Token);
                    _ = Handle(client);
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
        async Task<Request> Receive(TcpClient client, NetworkStream stream)
        {
            using var deadline = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token);
            deadline.CancelAfter(TimeSpan.FromSeconds(1));
            var peer = ((IPEndPoint)client.Client.RemoteEndPoint).Address;
            var pending = ReadRequest(stream, deadline.Token);
            if (pending.IsCompleted) return await pending;

            // Behind a buffering proxy every peer can be the same. Never
            // trust forwarded headers. Displace the oldest incomplete read
            // instead of refusing the next connection from that address.
            lock (_reading)
            {
                // A burst of buffered requests can reach accept() just before
                // the writes arrive. Allow brief overlap for these sockets.
                int peers = _reading.Count(p => p.Peer.Equals(peer));
                if (peers >= 4 || _reading.Count >= 32) deadline.CancelAfter(TimeSpan.FromMilliseconds(150));
                int oldest = peers >= 64 ? _reading.FindIndex(p => p.Peer.Equals(peer))
                    : _reading.Count >= 96 ? 0 : -1;
                if (oldest >= 0)
                {
                    var displaced = _reading[oldest].Deadline;
                    _reading.RemoveAt(oldest);
                    displaced.Cancel();
                }
                _reading.Add((peer, deadline));
            }
            try { return await pending; }
            finally { lock (_reading) _reading.Remove((peer, deadline)); }
        }

        async Task<Reply> Dispatch(Request request)
        {
            if (request == null) return null;
            bool login = request.Method == "POST" && request.Target is
                "/account/SP_Login_Submit_MAG.do" or "/svo/account/SP_Login_Submit_MAG.do";
            if (login)
            {
                if (!_loginCapacity.Wait(0)) return Unavailable;
                try { return await InSlot(_logins, request, null, null); }
                finally { _loginCapacity.Release(); }
            }
            var session = Authenticate(request.Cookie, out string token);
            if (session == null || request.Body.Length != 0)
                return await InSlot(_anonymous, request, session, token);

            // Count queued and running requests across all cookies for an
            // account. Never wait for the account while holding a global slot.
            AccountRequests account;
            lock (_accounts)
            {
                if (_signedInCount >= 80) return Unavailable;
                if (!_accounts.TryGetValue(session.Account, out account))
                    _accounts.Add(session.Account, account = new());
                if (account.Count >= 10) return Unavailable;
                account.Count++;
                _signedInCount++;
            }
            try
            {
                if (!await account.Running.WaitAsync(500, _stop.Token)) return Unavailable;
                try { return await InSlot(_signedIn, request, session, token); }
                finally { account.Running.Release(); }
            }
            finally
            {
                lock (_accounts)
                {
                    _signedInCount--;
                    if (--account.Count == 0) _accounts.Remove(session.Account);
                }
            }
        }

        async Task<Reply> InSlot(SemaphoreSlim slots, Request request, Session session, string token)
        {
            if (!await slots.WaitAsync(slots == _anonymous ? 0 : 500, _stop.Token)) return Unavailable;
            try
            {
                // A buffered request can complete synchronously on the accept loop.
                await Task.Yield();
                if (session != null && Authenticate(request.Cookie, out _) == null) return SignInRequired;
                return await Route(request, session, token);
            }
            finally { slots.Release(); }
        }

        async Task Handle(TcpClient client)
        {
            try
            {
                using var stream = client.GetStream();
                Reply reply;
                try { reply = await Dispatch(await Receive(client, stream)); }
                catch (OperationCanceledException) when (!_stop.IsCancellationRequested) { reply = Unavailable; }
                using var deadline = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token);
                deadline.CancelAfter(TimeSpan.FromSeconds(1));
                string status = reply == null ? "404 Not Found" :
                    ReferenceEquals(reply, Unavailable) ? "503 Service Unavailable" :
                    ReferenceEquals(reply, SignInRequired) ? "401 Unauthorized" : "200 OK";
                string type = reply?.Binary == true ? "application/octet-stream" : "text/xml; charset=utf-8";
                string cookie = reply?.Cookie == null ? "" : $"Set-Cookie: {reply.Cookie}\r\n";
                byte[] data = reply?.Body ?? Array.Empty<byte>();
                string header = $"HTTP/1.0 {status}\r\nConnection: close\r\nCache-Control: no-store\r\n{cookie}Content-Type: {type}\r\nContent-Length: {data.Length}\r\n\r\n";
                await stream.WriteAsync(Encoding.ASCII.GetBytes(header), deadline.Token);
                await stream.WriteAsync(data, deadline.Token);
            }
            catch (Exception error) when (error is OperationCanceledException or IOException or ObjectDisposedException) { }
            catch (Exception error) { _log($"MAG career statistics request failed error={error.GetType().Name}"); }
            finally { client.Dispose(); }
        }

        static async Task<Request> ReadRequest(NetworkStream stream, CancellationToken cancel)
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
            return new Request(first[0], first[1], headers.GetValueOrDefault("Cookie"), body);
        }
    }
}
