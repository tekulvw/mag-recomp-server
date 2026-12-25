using System.Reflection;
using DotNetty.Common.Internal.Logging;
using DotNetty.Transport.Channels;
using DotNetty.Transport.Channels.Embedded;
using RT.Models;
using Server.Medius;
using Server.Pipeline.Tcp;

// A synthetic in-memory channel; no network, client or game data.
internal static class ChannelRemovalChecks
{
    private static void Check(bool condition, string message) { if (!condition) throw new Exception(message); }

    public class RecordingLogger : DispatchProxy
    {
        public readonly List<string> Warnings = new List<string>();
        protected override object Invoke(MethodInfo method, object[] args)
        {
            if (method.Name == "Warn" && args.Length > 0 && args[0] is string text) lock (Warnings) Warnings.Add(text);
            return method.ReturnType == typeof(bool) ? false : null;
        }
    }

    private sealed class Probe : BaseMediusComponent
    {
        public readonly IInternalLogger Log = DispatchProxy.Create<IInternalLogger, RecordingLogger>();
        public RecordingLogger Recorded => (RecordingLogger)(object)Log;
        protected override IInternalLogger Logger => Log;
        public override int Port => 0;
        protected override Task ProcessMessage(BaseScertMessage message, IChannel clientChannel, ChannelData data) => Task.CompletedTask;
        public ScertServerHandler Handler => _scertHandler;
        public int PendingRemovals => _removals.Pending;
        public Probe()
        {
            _scertHandler = new ScertServerHandler();
            _scertHandler.OnChannelInactive += channel => _disconnectedQueue.Enqueue(channel);
        }
        // A channel whose authentication window has long passed, so every tick finds it to destroy.
        public void AddExpired(IChannel channel) =>
            _channelDatas[channel.Id.AsLongText()] = new ChannelData { TimeConnected = DateTime.UtcNow.AddDays(-1) };
        public bool HasData(IChannel channel) => _channelDatas.ContainsKey(channel.Id.AsLongText());
    }

    /// <summary>A channel to destroy is queued, logged and closed once, however many ticks see it before it closes.</summary>
    public static void RemovedOnce()
    {
        var probe = new Probe();
        var channel = new EmbeddedChannel(probe.Handler);
        Check(probe.Handler.GetChannels().Length == 1, "Synthetic channel not registered");
        probe.AddExpired(channel);
        int Removing() { lock (probe.Recorded.Warnings) return probe.Recorded.Warnings.Count(text => text.StartsWith("REMOVING CHANNEL")); }
        for (int tick = 0; tick < 40; tick++) probe.Tick().GetAwaiter().GetResult();
        Check(Removing() == 1 && probe.PendingRemovals == 1, $"Removal logged {Removing()} times over 40 ticks");

        // The channel closes: its data and pending removal go, and nothing is logged again.
        channel.CloseAsync().GetAwaiter().GetResult();
        channel.RunPendingTasks();
        for (int tick = 0; tick < 5 && probe.Handler.GetChannels().Length != 0; tick++) Thread.Sleep(50);
        probe.Tick().GetAwaiter().GetResult();
        Check(!probe.HasData(channel) && probe.PendingRemovals == 0 && probe.Handler.GetChannels().Length == 0, "Closed channel kept its removal");
        for (int tick = 0; tick < 10; tick++) probe.Tick().GetAwaiter().GetResult();
        Check(Removing() == 1, "Closed channel removed again");

        // Another channel to destroy still gets its own removal.
        var second = new EmbeddedChannel(probe.Handler);
        probe.AddExpired(second);
        probe.Tick().GetAwaiter().GetResult(); probe.Tick().GetAwaiter().GetResult();
        Check(Removing() == 2 && probe.PendingRemovals == 1, "A second channel was not removed once");
        second.CloseAsync().GetAwaiter().GetResult();
    }

    /// <summary>A removal can be requested again only after it ended (closed, or still open after its close).</summary>
    public static void Schedule()
    {
        var schedule = new ChannelRemovalSchedule();
        Check(schedule.TryBegin("a") && !schedule.TryBegin("a") && schedule.TryBegin("b") && schedule.Pending == 2, "Duplicate removal let through");
        schedule.End("a");
        Check(schedule.TryBegin("a") && !schedule.TryBegin(null) && schedule.Pending == 2, "Ended removal not retryable");
        schedule.End(null); schedule.End("missing");
        Check(schedule.Pending == 2, "Unknown end changed the schedule");
    }
}
