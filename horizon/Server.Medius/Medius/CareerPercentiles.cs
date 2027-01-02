using System;
using System.Collections.Generic;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using Npgsql;

namespace Server.Medius
{
    // A request compares today's value to the last complete population, minus
    // the same character's old value. Keep only the 100 possible cutoffs and
    // a byte per member per populated column, not character documents.
    internal sealed class CareerPercentiles
    {
        sealed class Column
        {
            readonly int[] _all = new int[100];
            readonly int[] _before = new int[100];
            readonly int[] _after = new int[100];
            readonly byte[] _rank;

            public Column(List<int> values, int count)
            {
                // Missing values (including unused weapons) are zero.
                int[] sorted = new int[count];
                values.CopyTo(sorted);
                Array.Sort(sorted);
                for (int p = 1; p <= 100; p++)
                {
                    // To earn p%, beat the ceil(p * population / 100)th value.
                    _all[p - 1] = sorted[(p * count - 1) / 100];
                    if (count == 1) continue;
                    int index = (p * (count - 1) - 1) / 100;
                    _before[p - 1] = sorted[index];
                    _after[p - 1] = sorted[index + 1];
                }
                _rank = new byte[count];
                for (int i = 0; i < values.Count; i++)
                    if (values[i] > 0) _rank[i] = (byte)LowerBound(_before, values[i]);
            }

            static int LowerBound(int[] cutoffs, int value)
            {
                int low = 0, high = cutoffs.Length;
                while (low < high)
                {
                    int mid = (low + high) / 2;
                    if (cutoffs[mid] < value) low = mid + 1;
                    else high = mid;
                }
                return low;
            }

            public int Compare(int row, int value)
            {
                if (row < 0) return LowerBound(_all, value);
                // Removing self shifts exactly the cutoffs at or above the
                // old value one place right. Equal neighbours are harmless.
                return Math.Clamp((int)_rank[row], LowerBound(_after, value), LowerBound(_before, value));
            }
        }

        readonly Dictionary<uint, int> _rows;
        readonly Dictionary<string, Column> _columns = new();
        public int Count => _rows.Count;

        public int Compare(uint id, string name, int value)
        {
            if (value == 0 || Count == 0) return 0;
            int row = _rows.GetValueOrDefault(id, -1);
            if (Count == 1 && row >= 0) return 0;
            // An omitted column was zero for everyone at refresh time.
            return _columns.TryGetValue(name, out var column) ? column.Compare(row, value) : 100;
        }

        CareerPercentiles(Dictionary<uint, int> rows) => _rows = rows;

        internal sealed class Builder
        {
            // Bound the temporary int columns as well as both snapshots.
            const int PopulationLimit = 131072;
            readonly Dictionary<uint, int> _rows = new();
            readonly Dictionary<string, List<int>> _values = new();

            public void Add(uint id, IEnumerable<(string Name, int Value)> fields)
            {
                int row = _rows.Count;
                if (row == PopulationLimit) throw new InvalidDataException("Career percentile population limit exceeded.");
                _rows.Add(id, row);
                foreach (var (name, value) in fields)
                {
                    if (value == 0) continue;
                    if (!_values.TryGetValue(name, out var values)) _values.Add(name, values = new());
                    while (values.Count < row) values.Add(0);
                    values.Add(value);
                }
            }

            public CareerPercentiles Build(CancellationToken cancel)
            {
                var snapshot = new CareerPercentiles(_rows);
                foreach (var (name, values) in _values)
                {
                    cancel.ThrowIfCancellationRequested();
                    snapshot._columns.Add(name, new Column(values, _rows.Count));
                }
                cancel.ThrowIfCancellationRequested();
                return snapshot;
            }
        }
    }

    public sealed partial class LocalCharacterStore
    {
        internal async Task ReadPercentilePopulationAsync(Action<StoredCharacter> visit, CancellationToken cancel)
        {
            if (_backend is not PostgresBackend pg)
            {
                foreach (var character in ReadDocument(requireExisting: true).Characters)
                    if (!character.Deleted) visit(character);
                return;
            }

            // Plain MVCC read. No gameplay connection, writer locks or outage
            // backoff. Scope the server timeout to this transaction only.
            await using var connection = await pg.Database.OpenStatisticsConnectionAsync(cancel);
            await using var transaction = await connection.BeginTransactionAsync(cancel);
            await using var command = new NpgsqlCommand("SET LOCAL statement_timeout = '60s'", connection, transaction);
            await command.ExecuteNonQueryAsync(cancel);
            command.CommandTimeout = 65;
            command.CommandText = """
                SELECT id, experience, totals
                FROM mag.characters LEFT JOIN mag.career_totals ON character_id = id
                WHERE deleted_at IS NULL AND (experience > 0 OR character_id IS NOT NULL)
                """;
            await using (var reader = await command.ExecuteReaderAsync(System.Data.CommandBehavior.SequentialAccess, cancel))
            {
                while (await reader.ReadAsync(cancel))
                {
                    cancel.ThrowIfCancellationRequested();
                    var character = new StoredCharacter {
                        Id = checked((uint)reader.GetInt64(0)),
                        Experience = reader.IsDBNull(1) ? 0 : reader.GetInt32(1),
                        Career = ReadStatistics<CareerTotals>(reader, "totals")
                    };
                    if (character.Career?.Valid == false) throw new InvalidDataException("Invalid career row.");
                    visit(character);
                }
            }
            await transaction.CommitAsync(cancel);
        }
    }
}
