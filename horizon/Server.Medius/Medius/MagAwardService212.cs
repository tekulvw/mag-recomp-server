using System;
using System.Globalization;
using System.IO;
using System.Net;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Web;

namespace Server.Medius
{
    /// <summary>Loopback backend for the binary awards query. The operator's
    /// HTTPS frontend forwards just this path. No credentials or other SVO data.</summary>
    public static class MagAwardService212
    {
        public const string Path = "/stats/Stats_BinaryStatsDownload_Submit.do";
        const string PortVariable = "MAG_V212_AWARDS_SVO_PORT";

        internal static void Start(Config.ServerSettings settings, Func<LocalCharacterStore> open, Action<string> log)
        {
            string value = Environment.GetEnvironmentVariable(PortVariable);
            if (value == null) return;
            if (!ushort.TryParse(value, NumberStyles.None, CultureInfo.InvariantCulture, out ushort port) || port == 0 ||
                settings.MagApplicationId != 20231 || settings.MagProtocolVersion != 1793 ||
                settings.EnableMagPluginAdapter || string.IsNullOrWhiteSpace(settings.MagCharacterStorePath))
                throw new InvalidDataException($"{PortVariable} requires a port (1-65535) and the main 1793 character store.");
            Listen(port, open(), log);
        }

        public static IDisposable Listen(ushort port, LocalCharacterStore store, Action<string> log)
        {
            var listener = new HttpListener();
            listener.Prefixes.Add($"http://127.0.0.1:{port}/stats/");
            listener.Start();
            log($"1793 awards service listening on loopback port {port}");
            // A slow form upload occupies one worker, never the entire listener.
            for (int i = 0; i < 4; i++) _ = Serve(listener, store, log);
            return listener;
        }

        public static byte[] Lookup(LocalCharacterStore store, string parameters)
        {
            var query = HttpUtility.ParseQueryString(parameters);
            if (query["blobType"] != "1" || query["gameMode"] != "0" ||
                !uint.TryParse(query["accountID"], NumberStyles.None, CultureInfo.InvariantCulture, out uint id) || id == 0) return null;
            return store.ReadAwardBlob(id);
        }

        static async Task Serve(HttpListener listener, LocalCharacterStore store, Action<string> log)
        {
            while (listener.IsListening)
            {
                HttpListenerContext context;
                try { context = await listener.GetContextAsync(); }
                catch (ObjectDisposedException) { return; }
                catch (HttpListenerException) { log("1793 awards listener stopped"); return; }
                using var response = context.Response;
                var request = context.Request;
                using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
                try
                {
                    response.StatusCode = 404;
                    if (request.Url.AbsolutePath != Path || request.HttpMethod is not ("GET" or "POST")) continue;
                    string parameters = request.Url.Query.TrimStart('?');
                    if (request.HasEntityBody)
                    {
                        if (request.ContentLength64 is < 0 or > 4096) { response.StatusCode = 413; continue; }
                        var bytes = new byte[request.ContentLength64];
                        // HttpListener streams may ignore cancellation during a pending read.
                        // Bound our wait as well and abort the connection on timeout.
                        await request.InputStream.ReadExactlyAsync(bytes, timeout.Token).AsTask().WaitAsync(timeout.Token);
                        parameters += "&" + Encoding.UTF8.GetString(bytes);
                    }
                    byte[] payload = Lookup(store, parameters);
                    if (payload == null) continue;
                    response.StatusCode = 200;
                    response.ContentType = "application/octet-stream";
                    response.Headers["Cache-Control"] = "no-store";
                    response.ContentLength64 = payload.Length;
                    await response.OutputStream.WriteAsync(payload, timeout.Token).AsTask().WaitAsync(timeout.Token);
                    log($"1793 awards blob served bytes={payload.Length}");
                }
                catch (Exception e) when (e is IOException or InvalidDataException or HttpListenerException or OperationCanceledException or UnauthorizedAccessException or ObjectDisposedException)
                {
                    log($"1793 awards query failed error={e.GetType().Name}");
                    response.Abort();
                }
            }
        }
    }
}
