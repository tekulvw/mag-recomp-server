using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Server.Medius
{
    /// <summary>
    /// Development lever for the 2.12 local worlds: pins the match profile a world forms next, so a client
    /// smoke test can reach one map and faction pair instead of a random one. Off unless
    /// <see cref="Variable"/> or <see cref="FileVariable"/> is set; unset, matchmaking is unchanged.
    /// <para>The value is a comma-separated list of <c>world=profile_id</c>. A world is <c>main</c> (alias
    /// <c>sabotage</c>) or the admin name of a configured extra world (<c>domination</c>, <c>acquisition</c>,
    /// <c>escalation</c>, <c>interdiction</c>). When the oldest queued human's faction is served by the pinned
    /// profile and that profile can form now, the world forms it; otherwise selection is the ordinary one.</para>
    /// <para><see cref="Variable"/> is read once at startup. <see cref="FileVariable"/> names a file with the
    /// same list (commas or new lines; <c>#</c> starts a comment) that is read again whenever it changes, at
    /// match formation, so the pin may change without a restart. A missing or empty file pins nothing.</para>
    /// Only a local world (<c>MAG_LOCAL_DME=1</c>, no <c>MAG_WORLD_REGISTRY</c>) of the 2.12 profile
    /// (application 20231, protocol 1793, <c>MAG_V212_LOCAL_GAMEPLAY=1</c>) may set either; anything else, a
    /// malformed list, a world that is not configured, or a profile a world's worker does not offer refuses startup.
    /// </summary>
    public sealed class MagDevelopmentProfilePins
    {
        public const string Variable = "MAG_V212_DEV_PIN_PROFILES";
        public const string FileVariable = "MAG_V212_DEV_PIN_PROFILES_FILE";
        public const string MainWorld = "main";

        readonly object _gate = new();
        readonly string _path;
        readonly IReadOnlyCollection<string> _worlds;
        readonly Action<string> _info, _error;
        IReadOnlyDictionary<string, string> _pins;
        (bool Exists, DateTime Written, long Length) _stamp;

        MagDevelopmentProfilePins(string path, IReadOnlyCollection<string> worlds, IReadOnlyDictionary<string, string> pins,
            Action<string> info, Action<string> error)
        {
            _path = path; _worlds = worlds; _pins = pins; _info = info ?? (_ => { }); _error = error ?? (_ => { });
        }

        /// <summary>Whether either variable is set (non-empty).</summary>
        public static bool Requested(Func<string, string> read) =>
            !string.IsNullOrEmpty(read(Variable)) || !string.IsNullOrEmpty(read(FileVariable));

        /// <summary>The process-wide startup check: either variable set outside a local 2.12 world, or both set,
        /// throws. Unset or empty never refuses startup.</summary>
        public static void CheckStartup(Func<string, string> read, int applicationId, uint protocol)
        {
            if (!Requested(read)) return;
            if (!string.IsNullOrEmpty(read(Variable)) && !string.IsNullOrEmpty(read(FileVariable)))
                throw new InvalidDataException($"Set {Variable} or {FileVariable}, not both.");
            if (applicationId != 20231 || protocol != 1793 || read("MAG_LOCAL_DME") != "1" ||
                !string.IsNullOrEmpty(read("MAG_WORLD_REGISTRY")) || read(MagRetail212CharacterProfile.LocalGameplayVariable) != "1")
                throw new InvalidDataException($"{Variable} and {FileVariable} require application 20231, protocol 1793, MAG_LOCAL_DME=1, " +
                    $"{MagRetail212CharacterProfile.LocalGameplayVariable}=1 and no MAG_WORLD_REGISTRY.");
        }

        /// <summary>Null when neither variable is set. <paramref name="worlds"/> are the configured worlds'
        /// names (<see cref="MainWorld"/> and the extra worlds' admin names). Invalid settings throw.</summary>
        public static MagDevelopmentProfilePins FromEnvironment(Func<string, string> read, int applicationId, uint protocol,
            IEnumerable<string> worlds, Action<string> info = null, Action<string> error = null)
        {
            CheckStartup(read, applicationId, protocol);
            if (!Requested(read)) return null;
            var configured = Array.AsReadOnly(worlds.ToArray());
            string path = read(FileVariable);
            if (string.IsNullOrEmpty(path))
            {
                var fixedPins = Parse(read(Variable), configured);
                return new MagDevelopmentProfilePins(null, configured, fixedPins, info, error);
            }
            var pins = new MagDevelopmentProfilePins(path, configured, Empty, info, error);
            var stamp = Stamp(path);
            pins._pins = stamp.Exists ? Parse(File.ReadAllText(path), configured) : Empty;
            pins._stamp = stamp;
            return pins;
        }

        static readonly IReadOnlyDictionary<string, string> Empty = new Dictionary<string, string>();

        /// <summary>Parses <c>world=profile_id</c> entries separated by commas or new lines; <c>#</c> starts a
        /// comment. Each world may appear once and must be one of <paramref name="worlds"/>
        /// (<c>sabotage</c> names <see cref="MainWorld"/>). Throws <see cref="InvalidDataException"/>.</summary>
        public static IReadOnlyDictionary<string, string> Parse(string value, IReadOnlyCollection<string> worlds)
        {
            ArgumentNullException.ThrowIfNull(worlds);
            var pins = new Dictionary<string, string>(StringComparer.Ordinal);
            foreach (var line in (value ?? "").Split('\n'))
            {
                int comment = line.IndexOf('#');
                foreach (var raw in (comment < 0 ? line : line[..comment]).Split(','))
                {
                    string entry = raw.Trim();
                    if (entry.Length == 0) continue;
                    int equals = entry.IndexOf('=');
                    if (equals < 0) throw new InvalidDataException($"{Variable} entry \"{entry}\" is not world=profile_id.");
                    string world = entry[..equals].Trim().ToLowerInvariant();
                    string profile = entry[(equals + 1)..].Trim();
                    if (world == "sabotage") world = MainWorld;
                    if (!worlds.Contains(world))
                        throw new InvalidDataException($"{Variable} names world \"{entry[..equals].Trim()}\"; configured worlds: " +
                            string.Join(", ", worlds) + (worlds.Contains(MainWorld) ? " (sabotage names main)." : "."));
                    if (profile.Length == 0 || profile.Any(c => char.IsWhiteSpace(c) || c == '=' || char.IsControl(c)))
                        throw new InvalidDataException($"{Variable} entry \"{entry}\" has no valid profile id.");
                    if (!pins.TryAdd(world, profile)) throw new InvalidDataException($"{Variable} pins world {world} twice.");
                }
            }
            return pins;
        }

        /// <summary>The profile pinned for <paramref name="world"/> now, or null. A pin file is read again
        /// when it changed; an unreadable or invalid file is logged and pins nothing until it is fixed.</summary>
        public string For(string world)
        {
            lock (_gate)
            {
                if (_path != null) Reload();
                return world != null && _pins.TryGetValue(world, out var profile) ? profile : null;
            }
        }

        /// <summary>The current pins, for logs.</summary>
        public string Describe()
        {
            lock (_gate)
            {
                string pins = _pins.Count == 0 ? "none" : string.Join(", ", _pins.OrderBy(p => p.Key, StringComparer.Ordinal).Select(p => $"{p.Key}={p.Value}"));
                return _path == null ? $"{pins} (from {Variable})" : $"{pins} (from {FileVariable}={_path}, read again when it changes)";
            }
        }

        void Reload()
        {
            (bool Exists, DateTime Written, long Length) stamp;
            try { stamp = Stamp(_path); }
            catch (Exception error) when (error is IOException || error is UnauthorizedAccessException) { stamp = default; }
            if (stamp == _stamp) return;
            _stamp = stamp;
            try
            {
                _pins = stamp.Exists ? Parse(File.ReadAllText(_path), _worlds) : Empty;
                _info($"Development profile pins changed: {Describe()}");
            }
            catch (Exception error) when (error is IOException || error is UnauthorizedAccessException || error is InvalidDataException)
            {
                _pins = Empty;
                _error($"Development profile pin file {_path} rejected ({error.Message}); no profile is pinned until it is fixed.");
            }
        }

        static (bool Exists, DateTime Written, long Length) Stamp(string path)
        {
            var info = new FileInfo(path);
            return info.Exists ? (true, info.LastWriteTimeUtc, info.Length) : (false, default, 0);
        }
    }
}
