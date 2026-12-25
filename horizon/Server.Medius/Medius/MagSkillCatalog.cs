using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;

namespace Server.Medius
{
    /// <summary>Skill rules loaded from the selected application's retained authored catalog. Purchase eligibility
    /// follows native CanPurchaseSkill: the target category's exact preceding tier, not total spend.</summary>
    public sealed class MagSkillCatalog
    {
        private sealed class Skill
        {
            public byte Cost;
            public int Tier;
            public string Category;
            public int? PrerequisiteId; // Authored metadata; native CanPurchaseSkill does not test it.
            public int? ParentId; // 2.12 trees only: the skill that must be owned first.
            public int LevelPrerequisite; // 2.12 trees only: minimum character level when above 1.
            public bool[] Available = new bool[3];
            public bool[] Resolved = new bool[3];
            public int[][] Equipment = new int[3][];
        }
        private static readonly string[] FactionNames = { "Green", "Black", "Red" };
        private readonly Dictionary<int, Skill> _skills = new Dictionary<int, Skill>();
        private readonly Dictionary<string, int[][]> _tiers = new Dictionary<string, int[][]>(StringComparer.Ordinal);
        private readonly HashSet<int> _purchaseEquipment = new HashSet<int>();
        // Ownership indices that some skill available to each faction can award, including
        // zero-cost creation skills. Anything outside this set is never awarded by a skill.
        private readonly HashSet<int>[] _awardable = { new HashSet<int>(), new HashSet<int>(), new HashSet<int>() };
        public int ApplicationId { get; private set; }
        /// <summary>The highest skill ordinal this catalog can define: 127 for the v1.0 Tiers table (the 1740 client
        /// sends a signed byte), 159 for the 2.12 tree table (five ownership words; the 1793 client sends 16 bits).</summary>
        public int MaximumSkillId { get; private set; } = 127;
        /// <summary>True for the 2.12 table: skills form trees by parent skill instead of v1.0 Tiers.</summary>
        public bool ParentTreeRules { get; private set; }
        private uint[] _respecFees = Array.Empty<uint>();
        /// <summary>The authored respec fees (the skill table's <c>ReSpec</c> rows), in respec-count order; empty when
        /// the catalog has none, and then no respec is possible.</summary>
        public IReadOnlyList<uint> RespecFees => _respecFees;
        private MagSkillCatalog() { }
        public static MagSkillCatalog Load(string path) => LoadForApplication(path, 20230);
        public static MagSkillCatalog LoadForApplication(string path, int applicationId)
        {
            try
            {
                using var document = JsonDocument.Parse(File.ReadAllBytes(path));
                var root = document.RootElement;
                if ((applicationId != 20230 && applicationId != 20231) ||
                    root.GetProperty("schema_version").GetInt32() != (applicationId == 20231 ? 2 : 1) ||
                    root.GetProperty("application_id").GetInt32() != applicationId)
                    throw new InvalidDataException("Unsupported skill catalog schema/application.");
                var result = new MagSkillCatalog { ApplicationId = applicationId };
                // Native retail AwardSkill skips tokens with no item binding; it
                // still deducts the skill cost and records the owned skill.
                var noAward = new HashSet<string>(StringComparer.Ordinal);
                if (root.TryGetProperty("equipment_tokens_without_item_ids", out var skipped))
                    foreach (var token in skipped.EnumerateArray())
                        if (string.IsNullOrWhiteSpace(token.GetString()) || !noAward.Add(token.GetString()))
                            throw new InvalidDataException("Invalid native no-award equipment token.");
                var aliases = new Dictionary<string, int[]>(StringComparer.Ordinal);
                foreach (var entry in root.GetProperty("equipment_token_item_ids").EnumerateObject())
                {
                    var ids = entry.Value.EnumerateArray().Select(value => value.GetInt32()).ToArray();
                    if (noAward.Contains(entry.Name) || string.IsNullOrWhiteSpace(entry.Name) || ids.Length == 0 || ids.Any(id => id < 0 || id >= 768) || ids.Distinct().Count() != ids.Length || !aliases.TryAdd(entry.Name, ids))
                        throw new InvalidDataException("Invalid skill equipment token/item ordinals.");
                }
                var table = root.GetProperty("table");
                foreach (var entry in table.GetProperty("Tiers").EnumerateObject())
                {
                    var data = entry.Value.GetProperty("MagCharacterSkillTier");
                    string category = data.GetProperty("Category").GetString();
                    if (string.IsNullOrWhiteSpace(category) || result._tiers.ContainsKey(category)) throw new InvalidDataException("Invalid skill tier category.");
                    var thresholds = new int[3][];
                    for (int faction = 0; faction < 3; faction++)
                    {
                        thresholds[faction] = new int[6];
                        var factionData = data.GetProperty(FactionNames[faction]);
                        for (int tier = 2; tier <= 5; tier++)
                        {
                            int threshold = factionData.GetProperty("Tier" + tier + "_PrereqPoints").GetInt32();
                            if (threshold < 0 || threshold > 255) throw new InvalidDataException("Invalid skill tier prerequisite points.");
                            thresholds[faction][tier] = threshold;
                        }
                    }
                    result._tiers.Add(category, thresholds);
                }
                var skillOrdinals = new HashSet<int>();
                foreach (var entry in table.GetProperty("Skills").EnumerateObject())
                {
                    const string prefix = "MagCharacterSkill";
                    if (!entry.Name.StartsWith(prefix, StringComparison.Ordinal) || !int.TryParse(entry.Name.Substring(prefix.Length), out int id) || id < 0 || id > 127 || !skillOrdinals.Add(id))
                        throw new InvalidDataException("Invalid native signed skill ordinal.");
                    var data = entry.Value.GetProperty("MagCharacterSkill");
                    if (data.ValueKind != JsonValueKind.Object) throw new InvalidDataException("Invalid skill definition.");
                    if (!data.EnumerateObject().Any()) continue; // Retained reserved skill slots are not purchasable.
                    var skill = new Skill { Cost = data.GetProperty("Cost").GetByte(), Tier = data.GetProperty("Tier").GetInt32(), Category = data.GetProperty("Category").GetString() };
                    if (skill.Tier < 0 || skill.Tier > 5 || string.IsNullOrWhiteSpace(skill.Category) || !result._tiers.ContainsKey(skill.Category))
                        throw new InvalidDataException("Invalid skill tier/category binding.");
                    if (data.TryGetProperty("PrereqID", out var prerequisite))
                    {
                        int prerequisiteId = prerequisite.GetInt32();
                        if (prerequisiteId < 0 || prerequisiteId > 127 || prerequisiteId == id) throw new InvalidDataException("Invalid authored skill prerequisite ordinal.");
                        skill.PrerequisiteId = prerequisiteId;
                    }
                    for (byte faction = 0; faction < 3; faction++)
                    {
                        var factionData = data.GetProperty(FactionNames[faction]);
                        skill.Available[faction] = factionData.GetProperty("Available").GetBoolean();
                        skill.Resolved[faction] = true;
                        var equipmentIds = new HashSet<int>();
                        JsonElement equipment;
                        bool hasEquipment = factionData.TryGetProperty("Equipment", out equipment) ||
                            (data.TryGetProperty("Default", out var defaults) && defaults.TryGetProperty("Equipment", out equipment));
                        if (hasEquipment)
                        {
                            foreach (var reward in equipment.EnumerateObject())
                            {
                                string token = reward.Value.GetProperty("element").GetString();
                                if (string.IsNullOrEmpty(token)) throw new InvalidDataException("Invalid skill equipment reward token.");
                                if (noAward.Contains(token)) continue;
                                if (!aliases.TryGetValue(token, out var ids)) { skill.Resolved[faction] = false; continue; }
                                // GetGlobalItemIndex scans authored ordinals ascending and returns
                                // the first token match; AwardSkill sets only that one item's bit.
                                equipmentIds.Add(ids.Min());
                                if (skill.Cost != 0) foreach (int itemId in ids) result._purchaseEquipment.Add(itemId);
                            }
                        }
                        skill.Equipment[faction] = equipmentIds.OrderBy(value => value).ToArray();
                        if (skill.Available[faction]) result._awardable[faction].UnionWith(equipmentIds);
                    }
                    result._skills.Add(id, skill);
                }
                if (table.TryGetProperty("ReSpec", out var respec)) result._respecFees = LoadRespecFees(respec);
                if (result._skills.Count == 0 || result._tiers.Count == 0) throw new InvalidDataException("Empty authored skill catalog.");
                return result;
            }
            catch (Exception e) when (e is JsonException || e is KeyNotFoundException || e is InvalidOperationException || e is FormatException || e is OverflowException)
            { throw new InvalidDataException("Invalid skill catalog JSON/schema.", e); }
        }
        /// <summary>
        /// The 2.12 skill table (schema 3, <c>rules: parent-tree</c>): up to 160 skills listed by ordinal, each with
        /// an optional parent and prerequisite ordinal, a level prerequisite, a cost and per-faction availability and
        /// awarded ownership bits, plus the authored respec fees. The caller binds the bytes to their source profile.
        /// </summary>
        internal static MagSkillCatalog LoadRetail212Bytes(byte[] bytes)
        {
            try
            {
                if (bytes == null || bytes.Length > 2097152) throw new InvalidDataException("2.12 skill catalog exceeds local bound.");
                using var document = JsonDocument.Parse(bytes);
                var root = document.RootElement;
                if (root.GetProperty("schema_version").GetInt32() != 3 || root.GetProperty("application_id").GetInt32() != 20231 ||
                    root.GetProperty("rules").GetString() != "parent-tree")
                    throw new InvalidDataException("Unsupported 2.12 skill catalog schema/application.");
                var result = new MagSkillCatalog { ApplicationId = 20231, MaximumSkillId = 159, ParentTreeRules = true };
                var rows = root.GetProperty("skills");
                if (rows.GetArrayLength() == 0 || rows.GetArrayLength() > 160) throw new InvalidDataException("Invalid 2.12 skill count.");
                int expected = 0;
                foreach (var row in rows.EnumerateArray())
                {
                    if (row.GetProperty("ordinal").GetInt32() != expected++) throw new InvalidDataException("2.12 skill ordinals must be contiguous from 0.");
                    var skill = new Skill { Cost = row.GetProperty("cost").GetByte(), Category = row.GetProperty("category").GetInt32().ToString(System.Globalization.CultureInfo.InvariantCulture),
                        LevelPrerequisite = row.GetProperty("level_prerequisite").GetInt32() };
                    int? Link(string name) => row.GetProperty(name).ValueKind == JsonValueKind.Null ? null : row.GetProperty(name).GetInt32();
                    skill.ParentId = Link("parent"); skill.PrerequisiteId = Link("prerequisite");
                    if (skill.LevelPrerequisite < 0 || skill.LevelPrerequisite > byte.MaxValue) throw new InvalidDataException("Invalid 2.12 skill level prerequisite.");
                    var factions = row.GetProperty("factions");
                    if (factions.GetArrayLength() != 3) throw new InvalidDataException("2.12 skills need three faction rows.");
                    for (byte faction = 0; faction < 3; faction++)
                    {
                        var data = factions[faction];
                        skill.Available[faction] = data.GetProperty("available").GetBoolean();
                        skill.Resolved[faction] = true;
                        var bits = data.GetProperty("equipment_bits").EnumerateArray().Select(value => value.GetInt32()).ToArray();
                        if (bits.Any(bit => bit < 0 || bit >= 768) || bits.Distinct().Count() != bits.Length) throw new InvalidDataException("Invalid 2.12 skill ownership bits.");
                        skill.Equipment[faction] = bits.OrderBy(value => value).ToArray();
                        if (skill.Available[faction]) result._awardable[faction].UnionWith(bits);
                        if (skill.Cost != 0) foreach (int bit in bits) result._purchaseEquipment.Add(bit);
                    }
                    result._skills.Add(expected - 1, skill);
                }
                foreach (var (id, skill) in result._skills)
                {
                    foreach (var link in new[] { skill.ParentId, skill.PrerequisiteId })
                        if (link is int other && (other == id || !result._skills.ContainsKey(other))) throw new InvalidDataException("Unresolved 2.12 skill link.");
                    var seen = new HashSet<int>();
                    for (int? cursor = id; cursor is int at; cursor = result._skills[at].ParentId)
                        if (!seen.Add(at)) throw new InvalidDataException("2.12 skill parents form a cycle.");
                }
                var fees = root.GetProperty("respec_fees").EnumerateArray().Select(value => value.GetUInt32()).ToArray();
                if (fees.Length == 0 || fees.Length > 256) throw new InvalidDataException("Invalid 2.12 respec fees.");
                result._respecFees = fees;
                return result;
            }
            catch (Exception e) when (e is JsonException || e is KeyNotFoundException || e is InvalidOperationException || e is FormatException || e is OverflowException || e is IndexOutOfRangeException)
            { throw new InvalidDataException("Invalid 2.12 skill catalog JSON/schema.", e); }
        }
        /// <summary>The cost of skill <paramref name="skillId"/>, or null when the catalog does not define it.</summary>
        internal byte? CostOf(int skillId) => _skills.TryGetValue(skillId, out var skill) ? skill.Cost : null;
        /// <summary>The ownership bits skill <paramref name="skillId"/> awards <paramref name="faction"/>; empty when undefined.</summary>
        internal int[] EquipmentOf(int skillId, byte faction) =>
            faction <= 2 && _skills.TryGetValue(skillId, out var skill) ? (int[])skill.Equipment[faction].Clone() : Array.Empty<int>();
        // Rows MagCharacterSkillReSpec0..N-1, each with one Points value: the fee for the respec after that many.
        private static uint[] LoadRespecFees(JsonElement respec)
        {
            const string prefix = "MagCharacterSkillReSpec";
            var fees = new SortedDictionary<int, uint>();
            foreach (var entry in respec.EnumerateObject())
            {
                if (!entry.Name.StartsWith(prefix, StringComparison.Ordinal) ||
                    !int.TryParse(entry.Name.Substring(prefix.Length), System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out int index) ||
                    index > 255 || !fees.TryAdd(index, entry.Value.GetProperty("MagCharacterSkillReSpec").GetProperty("Points").GetUInt32()))
                    throw new InvalidDataException("Invalid authored respec fee row.");
            }
            if (fees.Count == 0 || fees.Keys.Last() != fees.Count - 1) throw new InvalidDataException("Authored respec fee rows must be numbered from 0 without gaps.");
            return fees.Values.ToArray();
        }
        /// <summary>The fee for a character's next respec after <paramref name="respecCount"/> earlier ones: that row
        /// of the authored table, or its last row once the count runs past it. False when the catalog has no fees.</summary>
        public bool TryRespecFee(byte respecCount, out uint fee)
        {
            fee = 0;
            if (_respecFees.Length == 0) return false;
            fee = _respecFees[Math.Min(respecCount, _respecFees.Length - 1)];
            return true;
        }
        /// <summary>The fee the server charges for the next respec: the authored fee, lowered to <paramref name="cap"/>
        /// when one is set. False when the catalog has no fees.</summary>
        public bool TryRespecFee(byte respecCount, uint? cap, out uint fee)
        {
            if (!TryRespecFee(respecCount, out fee)) return false;
            if (cap is uint limit && fee > limit) fee = limit;
            return true;
        }
        /// <summary>
        /// The respec count to put in the record the client receives. The client works out the fee it shows itself:
        /// its skill screen looks up its own copy of the authored table with the record's count (the last row once the
        /// count runs past it), the same lookup the server does. With no cap, or when the authored fee is within the cap,
        /// that is the true count. When the cap lowers the fee, it is the highest count at or below the true one whose
        /// authored fee is within the cap, so the client shows the fee the server charges; with a cap below every authored
        /// fee it is 0, the cheapest the client can show. The stored count is never changed by this.
        /// </summary>
        public byte ClientRespecCount(byte respecCount, uint? cap)
        {
            if (cap is not uint limit || _respecFees.Length == 0) return respecCount;
            for (int count = Math.Min(respecCount, _respecFees.Length - 1); count >= 0; count--)
                if (_respecFees[count] <= limit) return count == Math.Min(respecCount, _respecFees.Length - 1) ? respecCount : (byte)count;
            return 0;
        }
        /// <summary>What a respec gives back for <paramref name="ownedSkills"/>: each defined skill's authored cost and
        /// the equipment that skill awarded <paramref name="faction"/>. Bits naming no defined skill refund nothing.</summary>
        internal (int Points, int[] Equipment) RespecRefund(byte faction, uint[] ownedSkills)
        {
            int points = 0; var equipment = new SortedSet<int>();
            if (faction > 2 || ownedSkills == null || ownedSkills.Length != 5) return (0, Array.Empty<int>());
            foreach (var (id, skill) in _skills)
            {
                if (!Has(ownedSkills, id)) continue;
                points += skill.Cost;
                equipment.UnionWith(skill.Equipment[faction]);
            }
            return (points, equipment.ToArray());
        }
        public bool RequiresPurchaseOwnership(int itemId) => _purchaseEquipment.Contains(itemId);
        /// <summary>True when a skill available to <paramref name="faction"/> can set this ownership index.</summary>
        public bool CanAward(byte faction, int ordinal) => faction <= 2 && _awardable[faction].Contains(ordinal);
        internal bool TryPurchase(byte faction, int skillId, byte points, uint[] ownedSkills, out byte cost, out int[] equipment, out string reason) =>
            TryPurchase(faction, skillId, points, ownedSkills, byte.MaxValue, out cost, out equipment, out reason);
        /// <summary>Purchase eligibility. v1.0 tables follow native CanPurchaseSkill's tier rule. 2.12 tree tables
        /// require the parent skill and any prerequisite skill to be owned and, when it is above 1, the level
        /// prerequisite to be met (the 2.12 client's purchase predicate); points, faction availability and the
        /// target not being owned apply to both.</summary>
        internal bool TryPurchase(byte faction, int skillId, byte points, uint[] ownedSkills, byte level, out byte cost, out int[] equipment, out string reason)
        {
            cost = 0; equipment = Array.Empty<int>(); reason = "invalid-skill";
            if (faction > 2 || skillId < 0 || skillId > MaximumSkillId || ownedSkills == null || ownedSkills.Length != 5 || !_skills.TryGetValue(skillId, out var skill)) return false;
            if (Has(ownedSkills, skillId)) { reason = "skill-already-owned"; return false; }
            if (!skill.Available[faction]) { reason = "skill-unavailable-for-faction"; return false; }
            if (!skill.Resolved[faction]) { reason = "skill-equipment-unresolved"; return false; }
            if (points < skill.Cost) { reason = "insufficient-skill-points"; return false; }
            if (ParentTreeRules)
            {
                if (skill.ParentId is int parent && !Has(ownedSkills, parent)) { reason = "skill-parent-not-owned"; return false; }
                if (skill.PrerequisiteId is int prerequisite && !Has(ownedSkills, prerequisite)) { reason = "skill-prerequisite-not-owned"; return false; }
                if (skill.LevelPrerequisite > 1 && level < skill.LevelPrerequisite) { reason = "skill-level-prerequisite-not-met"; return false; }
                cost = skill.Cost; equipment = (int[])skill.Equipment[faction].Clone(); reason = "skill-purchase-eligible"; return true;
            }
            int required = _tiers[skill.Category][faction][skill.Tier];
            if (required > 0)
            {
                int spent = _skills.Where(entry => Has(ownedSkills, entry.Key) && entry.Value.Category == skill.Category && entry.Value.Tier == skill.Tier - 1).Sum(entry => (int)entry.Value.Cost);
                if (spent < required) { reason = "skill-tier-prerequisite-not-met"; return false; }
            }
            cost = skill.Cost; equipment = (int[])skill.Equipment[faction].Clone(); reason = "skill-purchase-eligible"; return true;
        }
        private static bool Has(uint[] words, int id) => (words[id >> 5] & (1u << (id & 31))) != 0;
    }
}
