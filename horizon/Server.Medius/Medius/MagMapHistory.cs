using System;
using System.Collections.Generic;

namespace Server.Medius
{
    /// <summary>
    /// The last map each account was put on, shared by the 2.12 local worlds so a new match can avoid giving a
    /// player the same map twice in a row (<see cref="MagFactionMatchmaking.Select"/>). Kept in memory only, so a
    /// lobby restart forgets it, and bounded: past <see cref="Capacity"/> accounts the one recorded longest ago is
    /// forgotten. Maps are the keys of <see cref="MagFactionMatchmaking.MapKeys"/>. Thread safe; it calls nothing
    /// under its lock, so a world may use it while holding its own.
    /// </summary>
    public sealed class MagMapHistory
    {
        /// <summary>The operator's switch: on unless <c>0</c> (<see cref="MagV212Switch"/>).</summary>
        public const string Variable = "MAG_V212_AVOID_MAP_REPEATS";
        public const int DefaultCapacity = 4096;

        readonly object _gate = new();
        readonly Dictionary<string, LinkedListNode<(string Account, string Map)>> _byAccount = new(StringComparer.Ordinal);
        readonly LinkedList<(string Account, string Map)> _oldestFirst = new();
        public int Capacity { get; }
        public int Count { get { lock (_gate) return _byAccount.Count; } }

        public MagMapHistory(int capacity = DefaultCapacity)
        {
            ArgumentOutOfRangeException.ThrowIfLessThan(capacity, 1);
            Capacity = capacity;
        }

        /// <summary>The account was put on <paramref name="map"/>; it replaces the account's earlier map.</summary>
        public void Record(string account, string map)
        {
            ArgumentException.ThrowIfNullOrEmpty(account);
            ArgumentException.ThrowIfNullOrEmpty(map);
            lock (_gate)
            {
                if (_byAccount.Remove(account, out var previous)) _oldestFirst.Remove(previous);
                else if (_byAccount.Count >= Capacity)
                {
                    _byAccount.Remove(_oldestFirst.First.Value.Account);
                    _oldestFirst.RemoveFirst();
                }
                _byAccount[account] = _oldestFirst.AddLast((account, map));
            }
        }

        /// <summary>The account's last map, or null when none is remembered.</summary>
        public string LastMap(string account)
        {
            lock (_gate) return account != null && _byAccount.TryGetValue(account, out var node) ? node.Value.Map : null;
        }
    }
}
