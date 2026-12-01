using System;
using System.Linq;

namespace Server.Medius
{
    /// <summary>Operator startup policy. Gameplay acknowledges team feasibility
    /// against its loaded match catalog before Horizon opens any queues. The per-team
    /// minima have one entry per team: two, or three for a three-faction (Escalation)
    /// world, whose <c>configure_match</c> then names three.</summary>
    public sealed class MagMatchStartupPolicy
    {
        readonly int[] _minimumPerTeam;
        public int MinimumPlayers { get; }
        public int MaximumPlayers { get; }
        /// <summary>Teams the minima name: 2, or 3 for a three-faction world.</summary>
        public int TeamCount => _minimumPerTeam.Length;
        /// <summary>A copy of the per-team minima.</summary>
        public int[] MinimumPerTeam => (int[])_minimumPerTeam.Clone();
        public MagMatchStartupPolicy(int minimumPlayers, int maximumPlayers, int[] minimumPerTeam)
        {
            _minimumPerTeam = minimumPerTeam == null ? new[] { 0, 0 } : (int[])minimumPerTeam.Clone();
            if (maximumPlayers < 1 || maximumPlayers > 64 || minimumPlayers < 1 || minimumPlayers > maximumPlayers ||
                _minimumPerTeam.Length is not (2 or 3) || _minimumPerTeam.Any(n => n < 0 || n > maximumPlayers) ||
                _minimumPerTeam.Sum(n => (long)n) > maximumPlayers)
                throw new ArgumentException("Startup minima require a positive total and two or three nonnegative team counts within match capacity.");
            MinimumPlayers = Math.Max(minimumPlayers, _minimumPerTeam.Sum());
            MaximumPlayers = maximumPlayers;
        }
        /// <param name="profileHumans">The profile's human capacity (<see cref="MagMatchProfile.HumanCapacity"/>),
        /// which is its world size only for rows of at most 64.</param>
        public MagMatchStartupPolicy WithProfileMaximum(int profileHumans) =>
            new MagMatchStartupPolicy(MinimumPlayers, Math.Min(MaximumPlayers, profileHumans), _minimumPerTeam);

        /// <param name="protocol">The clients' wire protocol, sent only when given (1793 for 2.12). Omitted,
        /// the worker assumes the application's legacy protocol, and the request is unchanged.</param>
        public object ConfigureRequest(string requestId, int applicationId, uint? protocol = null) => protocol == null
            ? new
            {
                v = 2, request_id = requestId, op = "configure_match", application_id = applicationId,
                minimum_players = MinimumPlayers, maximum_players = MaximumPlayers,
                minimum_players_per_team = (int[])_minimumPerTeam.Clone()
            }
            : new
            {
                v = 2, request_id = requestId, op = "configure_match", application_id = applicationId,
                minimum_players = MinimumPlayers, maximum_players = MaximumPlayers,
                minimum_players_per_team = (int[])_minimumPerTeam.Clone(), protocol = protocol.Value
            };
    }
}
