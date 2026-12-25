using System;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace Server.Medius
{
    /// <summary>
    /// Optional <c>GET /metrics</c> for a Prometheus scraper (docs/metrics.md), on its own port so
    /// scraping never needs the admin API's secret. It is unauthenticated and carries counts only;
    /// never route it outside the cluster. Off unless <see cref="ListenVariable"/> is set.
    /// </summary>
    public sealed class MagMetricsEndpoint : IAsyncDisposable
    {
        public const string ListenVariable = "MAG_METRICS_LISTEN";
        const int MaximumHeadBytes = 4096;
        const int MaximumConnections = 4;
        static readonly TimeSpan RequestTimeout = TimeSpan.FromSeconds(5);

        readonly Func<string> _render;
        readonly Action<string> _log;
        readonly TcpListener _listener;
        readonly SemaphoreSlim _connections = new(MaximumConnections);
        readonly CancellationTokenSource _stop = new();
        Task _acceptLoop = Task.CompletedTask;

        public MagMetricsEndpoint(IPEndPoint listen, Func<string> render, Action<string> log = null)
        {
            _render = render ?? throw new ArgumentNullException(nameof(render));
            _log = log ?? (_ => { });
            _listener = new TcpListener(listen ?? throw new ArgumentNullException(nameof(listen)));
        }

        /// <summary>Null when the endpoint is off; throws <see cref="ArgumentException"/> for an invalid value.</summary>
        public static IPEndPoint Load(Func<string, string> read)
        {
            string listen = read(ListenVariable)?.Trim();
            if (string.IsNullOrEmpty(listen)) return null;
            int colon = listen.LastIndexOf(':');
            if (colon <= 0 || !IPEndPoint.TryParse(listen, out var endpoint) || endpoint.Port < 1 ||
                !int.TryParse(listen.AsSpan(colon + 1), System.Globalization.NumberStyles.None, null, out int port) || port != endpoint.Port)
                throw new ArgumentException($"{ListenVariable} must be an IP address and port, for example 0.0.0.0:9464.");
            return endpoint;
        }

        public IPEndPoint LocalEndPoint => (IPEndPoint)_listener.LocalEndpoint;

        public void Start()
        {
            try { _listener.Start(); }
            catch (SocketException error)
            { throw new InvalidOperationException($"{ListenVariable}: cannot listen on {_listener.LocalEndpoint}: {error.SocketErrorCode}.", error); }
            _acceptLoop = AcceptLoop();
        }

        public async ValueTask DisposeAsync()
        {
            _stop.Cancel();
            _listener.Stop();
            await _acceptLoop;
        }

        async Task AcceptLoop()
        {
            while (!_stop.IsCancellationRequested)
            {
                TcpClient client;
                try { client = await _listener.AcceptTcpClientAsync(_stop.Token); }
                catch (OperationCanceledException) { return; }
                catch (ObjectDisposedException) { return; }
                catch (SocketException) { if (_stop.IsCancellationRequested) return; await Task.Delay(100); continue; }
                if (!_connections.Wait(0)) { client.Dispose(); continue; }
                _ = Task.Run(async () =>
                {
                    try { await Serve(client); }
                    catch (Exception error) when (error is OperationCanceledException || error is System.IO.IOException || error is SocketException) { }
                    catch (Exception error) { _log("metrics: scrape failed: " + error.GetType().Name); }
                    finally { client.Dispose(); _connections.Release(); }
                });
            }
        }

        async Task Serve(TcpClient client)
        {
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token);
            timeout.CancelAfter(RequestTimeout);
            var stream = client.GetStream();
            var buffer = new byte[MaximumHeadBytes];
            int length = 0;
            while (buffer.AsSpan(0, length).IndexOf("\r\n\r\n"u8) < 0)
            {
                if (length == buffer.Length) return;
                int read = await stream.ReadAsync(buffer.AsMemory(length), timeout.Token);
                if (read == 0) return;
                length += read;
            }
            string line = Encoding.ASCII.GetString(buffer, 0, buffer.AsSpan(0, length).IndexOf((byte)'\r'));
            var words = line.Split(' ');
            string status, allow = "";
            byte[] body = Array.Empty<byte>();
            if (words.Length != 3) status = "400 Bad Request";
            else if (words[1].Split('?')[0] != "/metrics") status = "404 Not Found";
            else if (words[0] != "GET") { status = "405 Method Not Allowed"; allow = "Allow: GET\r\n"; }
            else { status = "200 OK"; body = Encoding.UTF8.GetBytes(_render()); }
            await stream.WriteAsync(Encoding.ASCII.GetBytes($"HTTP/1.1 {status}\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\n" +
                $"Content-Length: {body.Length}\r\n{allow}Connection: close\r\n\r\n"), timeout.Token);
            await stream.WriteAsync(body, timeout.Token);
            await stream.FlushAsync(timeout.Token);
        }
    }
}
