using System;
using System.Collections.Generic;
using System.IO;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using Npgsql;

namespace Server.Medius
{
    internal readonly record struct KillDeathRatio(long Kills, long Deaths) : IComparable<KillDeathRatio>
    {
        // A missing sample (the default struct) is 0/1. Both products of
        // nonnegative Int64 totals and the scaled numerator fit in Int128.
        long Denominator => Math.Max(1, Deaths);
        public int WireValue => (int)Int128.Min(int.MaxValue, (Int128)Kills * 10000 / Denominator);
        public int CompareTo(KillDeathRatio other) =>
            ((Int128)Kills * other.Denominator).CompareTo((Int128)other.Kills * Denominator);
    }

    internal readonly record struct CareerField(string Name, int Value, KillDeathRatio? Ratio = null);

    // A request compares today's value to the last complete population, minus
    // the same character's old value. Keep only the 99 possible cutoffs and
    // a byte per member per populated column, not character documents.
    internal sealed class CareerPercentiles
    {
        sealed class Column<T> where T : struct, IComparable<T>
        {
            readonly T[] _all = new T[99];
            readonly T[] _before = new T[99];
            readonly T[] _after = new T[99];
            readonly byte[] _rank;

            public Column(List<T[]> values, T[] sorted)
            {
                // Missing values (including unused weapons) are zero.
                int count = sorted.Length;
                int copied = 0;
                foreach (var block in values)
                {
                    int length = Math.Min(block.Length, count - copied);
                    Array.Copy(block, 0, sorted, copied, length);
                    copied += length;
                }
                Array.Clear(sorted, copied, count - copied);
                Array.Sort(sorted);
                for (int p = 1; p <= 99; p++)
                {
                    // To earn p%, beat the ceil(p * population / 100)th value.
                    _all[p - 1] = sorted[(p * count - 1) / 100];
                    if (count == 1) continue;
                    int index = (p * (count - 1) - 1) / 100;
                    _before[p - 1] = sorted[index];
                    _after[p - 1] = sorted[index + 1];
                }
                _rank = new byte[count];
                for (int i = 0; i < copied; i++)
                {
                    T value = values[i / BlockSize][i % BlockSize];
                    if (value.CompareTo(default) > 0) _rank[i] = (byte)LowerBound(_before, value);
                }
            }

            static int LowerBound(T[] cutoffs, T value)
            {
                int low = 0, high = cutoffs.Length;
                while (low < high)
                {
                    int mid = (low + high) / 2;
                    if (cutoffs[mid].CompareTo(value) < 0) low = mid + 1;
                    else high = mid;
                }
                return low;
            }

            public int Compare(int row, T value)
            {
                if (row < 0) return LowerBound(_all, value);
                // Removing self shifts exactly the cutoffs at or above the
                // old value one place right. Equal neighbours are harmless.
                return Math.Clamp((int)_rank[row], LowerBound(_after, value), LowerBound(_before, value));
            }
        }

        readonly Dictionary<uint, int> _rows;
        readonly Dictionary<string, Column<int>> _columns = new();
        Column<KillDeathRatio> _ratios;
        public int Count => _rows.Count;

        public int Compare(uint id, CareerField field)
        {
            if (Count == 0) return 0;
            int row = _rows.GetValueOrDefault(id, -1);
            if (Count == 1 && row >= 0) return 0;
            // An omitted column was zero for everyone at refresh time.
            if (field.Ratio is { } ratio)
                return ratio.Kills == 0 ? 0 : _ratios?.Compare(row, ratio) ?? 99;
            if (field.Value == 0) return 0;
            return _columns.TryGetValue(field.Name, out var column) ? column.Compare(row, field.Value) : 99;
        }

        CareerPercentiles(Dictionary<uint, int> rows) => _rows = rows;

        const int BlockSize = 1024;
        internal sealed class CapacityException : Exception { }

        internal sealed class Builder
        {
            // Count even the implicit zeroes. At most 24 MiB of int blocks
            // and 6 MiB of ranks per snapshot, independent of field density.
            const int CellLimit = 6 * 1024 * 1024;
            const int PopulationLimit = 131072;
            readonly Dictionary<uint, int> _rows = new();
            readonly Dictionary<string, List<int[]>> _values = new();
            readonly List<KillDeathRatio[]> _ratios = new();
            // The two Int64 counters cost four Int32 cells per character.
            int Width => _values.Count + (_ratios.Count == 0 ? 0 : 4);

            public void Add(uint id, IEnumerable<CareerField> fields)
            {
                int row = _rows.Count;
                int blocks = row / BlockSize + 1;
                int maxColumns = CellLimit / (blocks * BlockSize);
                if (row == PopulationLimit || Width > maxColumns) throw new CapacityException();
                _rows.Add(id, row);
                foreach (var (name, value, ratio) in fields)
                {
                    if (ratio is { Kills: > 0 } sample)
                    {
                        if (_ratios.Count == 0 && Width + 4 > maxColumns) throw new CapacityException();
                        while (_ratios.Count < blocks) _ratios.Add(new KillDeathRatio[BlockSize]);
                        _ratios[blocks - 1][row % BlockSize] = sample;
                        continue;
                    }
                    if (value == 0) continue;
                    if (!_values.TryGetValue(name, out var values))
                    {
                        if (Width == maxColumns) throw new CapacityException();
                        _values.Add(name, values = new());
                    }
                    while (values.Count < blocks) values.Add(new int[BlockSize]);
                    values[blocks - 1][row % BlockSize] = value;
                }
            }

            public CareerPercentiles Build(CancellationToken cancel)
            {
                var snapshot = new CareerPercentiles(_rows);
                var sorted = new int[_rows.Count];
                foreach (var (name, values) in _values)
                {
                    cancel.ThrowIfCancellationRequested();
                    snapshot._columns.Add(name, new Column<int>(values, sorted));
                }
                if (_ratios.Count != 0)
                    snapshot._ratios = new Column<KillDeathRatio>(_ratios, new KillDeathRatio[_rows.Count]);
                cancel.ThrowIfCancellationRequested();
                return snapshot;
            }
        }
    }

    public sealed partial class LocalCharacterStore
    {
        internal async Task<int> ReadPercentilePopulationAsync(Action<StoredCharacter> visit, CancellationToken cancel)
        {
            int skipped = 0;
            if (_backend is not PostgresBackend pg)
            {
                foreach (var character in ReadDocument(requireExisting: true).Characters)
                    if (!character.Deleted) visit(character);
                return 0;
            }

            // Each batch is one implicit transaction. PostgreSQL releases
            // ACCESS SHARE at the end of the page, even if the client pauses
            // between pages. SET LOCAL never changes other pool users.
            await using var connection = await pg.Database.OpenStatisticsConnectionAsync(cancel);
            const int pageSize = 256;
            await using var batch = new NpgsqlBatch(connection);
            batch.BatchCommands.Add(new NpgsqlBatchCommand("SET LOCAL statement_timeout = '1s'"));
            // Look up at most one totals row per ID. A bulk join can rescan
            // the entire totals table per page. Even a full set of 4096
            // weapon triples and five modes fits in 512 KiB as JSONB text.
            var page = new NpgsqlBatchCommand($"""
                SELECT id, deleted_at IS NOT NULL, experience,
                  CASE WHEN octet_length(totals::text) > 524288 THEN 'null'::jsonb ELSE totals END AS totals
                FROM (
                  SELECT id, deleted_at, experience FROM mag.characters
                  WHERE id > $1 ORDER BY id LIMIT {pageSize}
                ) AS characters LEFT JOIN LATERAL (
                  SELECT totals FROM mag.career_totals WHERE character_id = id LIMIT 1
                ) AS career ON deleted_at IS NULL
                ORDER BY id
                """);
            var cursor = new NpgsqlParameter<long> { TypedValue = 0 };
            page.Parameters.Add(cursor);
            batch.BatchCommands.Add(page);
            while (true)
            {
                int read = 0;
                await using var reader = await batch.ExecuteReaderAsync(System.Data.CommandBehavior.SequentialAccess, cancel);
                while (await reader.ReadAsync(cancel))
                {
                    cancel.ThrowIfCancellationRequested();
                    read++;
                    cursor.TypedValue = reader.GetInt64(0);
                    if (reader.GetBoolean(1)) continue;
                    var character = new StoredCharacter {
                        Id = checked((uint)cursor.TypedValue),
                        Experience = reader.IsDBNull(2) ? 0 : reader.GetInt32(2)
                    };
                    try
                    {
                        character.Career = ReadStatistics<CareerTotals>(reader, "totals");
                        if (character.Career?.Valid == false) { skipped++; continue; }
                        visit(character);
                    }
                    // Include invalid JSON shapes and overflow summing modes.
                    // Database and capacity failures still abort the whole scan.
                    catch (Exception error) when (error is JsonException or InvalidDataException or OverflowException)
                    {
                        skipped++;
                    }
                }
                if (read < pageSize) return skipped;
            }
        }
    }
}
