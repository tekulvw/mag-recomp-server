using System.Diagnostics;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json.Nodes;
using Server.Medius;

// How the bridge finds one reply in what a worker sends: where it ends, how long it may be, and what a
// connection that breaks or carries more than one reply means. A synthetic loopback worker sends the bytes.
internal static class BridgeFramingChecks
{
    static readonly int Limit = GameplayReplyLimits.Legacy.ResponseBytes;

    static void Check(bool condition, string message) { if (!condition) throw new Exception(message); }

    public static void Run() => RunAsync().GetAwaiter().GetResult();

    /// <summary>One valid reply of exactly <paramref name="size"/> bytes, without its line end.</summary>
    static string Reply(string id, int size = 0) => new JsonObject {
        ["v"] = 2, ["request_id"] = id, ["ok"] = true, ["error"] = null, ["messages"] = new JsonArray()
    }.ToJsonString().PadRight(size);

    /// <summary>One request to a worker that sends <paramref name="parts"/>, each on its own, and then closes
    /// the connection, resets it, or keeps it open until the bridge has answered.</summary>
    static async Task<GameplayBridgeResponse> Ask(string after, params Func<string, string>[] parts)
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        var answered = new TaskCompletionSource();
        var worker = Task.Run(async () =>
        {
            using var socket = await listener.AcceptTcpClientAsync();
            socket.NoDelay = true;
            using var stream = socket.GetStream();
            using var reader = new StreamReader(stream);
            string id = JsonNode.Parse((await reader.ReadLineAsync())!)!["request_id"]!.GetValue<string>();
            try
            {
                foreach (var part in parts)
                {
                    await stream.WriteAsync(Encoding.ASCII.GetBytes(part(id)));
                    if (parts.Length > 1) await Task.Delay(20);
                }
                if (after == "open") await answered.Task;
                if (after == "reset") socket.LingerState = new LingerOption(true, 0);
            }
            catch (IOException) { } // The bridge had enough and closed the connection.
        });
        var bridge = new GameplayBridge("127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port);
        var reply = await bridge.RequestEventAsync(new { v = 2, request_id = "synthetic-framing", op = "event" });
        answered.SetResult();
        await worker.WaitAsync(TimeSpan.FromSeconds(10));
        return reply;
    }

    static async Task RunAsync()
    {
        async Task Expect(GameplayBridgeFailure failure, string what, string after, params Func<string, string>[] parts)
        {
            var elapsed = Stopwatch.StartNew();
            var reply = await Ask(after, parts);
            Check(reply.Failure == failure && reply.Ok == (failure == GameplayBridgeFailure.None), $"{what}: {reply.Failure}");
            Check(elapsed.Elapsed < TimeSpan.FromSeconds(4), $"{what}: the bridge waited for more");
        }
        const GameplayBridgeFailure none = GameplayBridgeFailure.None, malformed = GameplayBridgeFailure.MalformedResponse,
            unavailable = GameplayBridgeFailure.Unavailable;

        // The line end completes a reply, wherever the network cuts it, also while the connection stays open.
        foreach (int size in new[] { 0, 8191, 8192, 8193, 16384 })
            await Expect(none, $"A reply of {size} bytes", "open", id => Reply(id, size) + "\n");
        await Expect(none, "A reply in three pieces", "open", id => Reply(id)[..10], id => Reply(id)[10..], _ => "\n");
        await Expect(malformed, "An empty line", "open", _ => "\n");

        // A reply may be as long as the limit, not counting its line end. One byte more is refused at once.
        await Expect(none, "A reply at the limit", "open", id => Reply(id, Limit) + "\n");
        await Expect(none, "A reply at the limit whose line end comes later", "open", id => Reply(id, Limit), _ => "\n");
        await Expect(malformed, "A reply over the limit", "open", id => Reply(id, Limit + 1) + "\n");
        await Expect(malformed, "A reply over the limit without an end", "open", id => Reply(id, Limit + 1));

        // Without its line end a reply is not complete, whatever it looks like.
        await Expect(unavailable, "A connection closed without a reply", "close");
        await Expect(unavailable, "A connection closed before the line end", "close", id => Reply(id));
        await Expect(unavailable, "A connection closed at the limit", "close", id => Reply(id, Limit));
        await Expect(unavailable, "A connection reset before the line end", "reset", id => Reply(id), _ => " ");

        // Only the first of several replies counts. The rest is neither read into it nor held against the limit.
        await Expect(none, "Two replies at once", "open", id => Reply(id) + "\n" + Reply("synthetic-another") + "\n");
        await Expect(malformed, "Another request's reply first", "open", id => Reply("synthetic-another") + "\n" + Reply(id) + "\n");
        await Expect(none, "A reply at the limit with another behind it", "open", id => Reply(id, Limit) + "\n" + Reply(id, 5000) + "\n");
        await Expect(none, "A reply with an unfinished one behind it", "close", id => Reply(id) + "\n{\"v\":2,");
    }
}
