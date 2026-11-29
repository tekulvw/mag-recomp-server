using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text.Json;

namespace Server.Medius
{
    /// <summary>
    /// Source-bound 2.12 character catalogs for protocol 1793 lobby testing: the Armory, progression (with its
    /// Training-completion rule) and the 2.12 skill trees. Unlike <see cref="MagRetail212BootstrapProfile"/> it
    /// accepts and hash-checks the skill and Training catalogs and leaves the starting level, Training level and
    /// respec floor/cap to the usual operator settings. Gameplay worlds stay refused unless
    /// <see cref="LocalGameplayVariable"/> opts in to one local world. Selected when the manifest
    /// named by <c>MAG_CHARACTER_BOOTSTRAP_PROFILE</c> has the format <see cref="Format"/>.
    /// </summary>
    public sealed class MagRetail212CharacterProfile
    {
        public const string Format = "mag-retail-v212-lobby-v1";
        public const string Name = "retail-v2.12-character";
        /// <summary>Opt-in (value 1) to one local 2.12 gameplay world: <c>MAG_LOCAL_DME=1</c> with a single
        /// gameplay worker and no registry. Unset or 0 keeps the lobby-only profile.</summary>
        public const string LocalGameplayVariable = "MAG_V212_LOCAL_GAMEPLAY";
        public MagLoadoutCatalog Armory { get; private set; }
        public MagProgressionCatalog Progression { get; private set; }
        public MagSkillCatalog Skills { get; private set; }
        /// <summary>The Training-completion rule, or null when <c>MAG_TRAINING_COMPLETION_CATALOG</c> is unset.</summary>
        public MagTrainingCompletionCatalog Training { get; private set; }
        private MagRetail212CharacterProfile() { }

        /// <summary>True when <paramref name="profilePath"/> names a readable manifest of this format. Anything else
        /// (missing, unreadable, another format) is left to the bootstrap profile, which reports it.</summary>
        public static bool IsCharacterManifest(string profilePath)
        {
            try
            {
                using var manifest = JsonDocument.Parse(MagRetail212BootstrapProfile.ReadBounded(profilePath, 16384, MagRetail212BootstrapProfile.ProfileVariable));
                return manifest.RootElement.ValueKind == JsonValueKind.Object &&
                    manifest.RootElement.TryGetProperty("format", out var format) && format.ValueKind == JsonValueKind.String && format.GetString() == Format;
            }
            catch (Exception error) when (error is InvalidDataException || error is JsonException) { return false; }
        }

        public static MagRetail212CharacterProfile Load(int applicationId, uint protocol, Func<string, string> read)
        {
            if (applicationId != 20231 || protocol != 1793)
                throw new InvalidDataException("The 2.12 character profile requires application 20231/protocol 1793.");
            if (read == null) throw new InvalidDataException("Character profile configuration reader is missing.");
            string dme = read("MAG_LOCAL_DME");
            string localGameplay = read(LocalGameplayVariable);
            if (!string.IsNullOrEmpty(localGameplay) && localGameplay != "0" && localGameplay != "1")
                throw new InvalidDataException(LocalGameplayVariable + " must be 0 or 1.");
            if (localGameplay == "1")
            {
                // The opt-in single 2.12 world: one local DME with one gameplay worker.
                if (dme != "1") throw new InvalidDataException(LocalGameplayVariable + "=1 requires MAG_LOCAL_DME=1.");
            }
            else if (!string.IsNullOrEmpty(dme) && dme != "0")
                throw new InvalidDataException("The 2.12 character profile requires MAG_LOCAL_DME=0 unless " + LocalGameplayVariable + "=1.");
            if (!string.IsNullOrEmpty(read("MAG_WORLD_REGISTRY")))
                throw new InvalidDataException("MAG_WORLD_REGISTRY is unqualified for the 2.12 character profile; omit it.");
            string profilePath = read(MagRetail212BootstrapProfile.ProfileVariable);
            try
            {
                using var manifest = JsonDocument.Parse(MagRetail212BootstrapProfile.ReadBounded(profilePath, 16384, MagRetail212BootstrapProfile.ProfileVariable));
                var root = manifest.RootElement;
                if (root.GetProperty("format").GetString() != Format) throw new InvalidDataException("Unsupported 2.12 character manifest format.");
                RequireIdentity(root);
                var policy = root.GetProperty("policy");
                if (policy.GetProperty("initial_level").GetInt32() != 1 || policy.GetProperty("additional_skill_points").GetInt32() != 0 ||
                    policy.GetProperty("additional_leadership_points").GetInt32() != 0 || policy.GetProperty("authored_kits").GetInt32() != 3 ||
                    policy.GetProperty("wire_loadouts").GetInt32() != 5 || policy.GetProperty("update_id").GetInt32() != 1 ||
                    policy.GetProperty("starter_skills").GetArrayLength() != 1 || policy.GetProperty("starter_skills")[0].GetInt32() != 0 ||
                    policy.GetProperty("training_flag_mask").GetInt32() != 1 || !policy.GetProperty("training_rewards").GetBoolean() ||
                    policy.GetProperty("gameplay_worlds").GetBoolean())
                    throw new InvalidDataException("Unsupported 2.12 character operator policy.");
                string progressionPath = read("MAG_PROGRESSION_CATALOG");
                byte[] armory = ReadCatalog(root, "armory", profilePath, read("MAG_RETAIL_ARMORY_CATALOG"));
                byte[] progression = ReadCatalog(root, "progression", profilePath, progressionPath);
                byte[] skills = ReadCatalog(root, "skills", profilePath, read("MAG_RETAIL_SKILL_CATALOG"));
                using (var data = JsonDocument.Parse(progression))
                {
                    var creation = data.RootElement.GetProperty("creation_settings").GetProperty("root_defaults");
                    if (creation.GetProperty("StartingLevel").GetInt32() != 1 || creation.GetProperty("AdditionalSkillPoints").GetInt32() != 0 ||
                        (creation.TryGetProperty("AdditionalLeadershipPoints", out var leadership) && leadership.GetUInt32() != 0))
                        throw new InvalidDataException("Progression conflicts with the character creation policy.");
                }
                var result = new MagRetail212CharacterProfile {
                    Armory = MagLoadoutCatalog.LoadRetailBytes(armory),
                    Progression = MagProgressionCatalog.LoadBytes(progression, 20231),
                    Skills = MagSkillCatalog.LoadRetail212Bytes(skills)};
                string training = read("MAG_TRAINING_COMPLETION_CATALOG");
                if (!string.IsNullOrEmpty(training))
                {
                    // Training reads the same progression member, so it cannot name different bytes.
                    if (!Path.IsPathFullyQualified(training) || Path.GetFullPath(training) != Path.GetFullPath(progressionPath))
                        throw new InvalidDataException("MAG_TRAINING_COMPLETION_CATALOG must name the profile's progression catalog.");
                    result.Training = MagTrainingCompletionCatalog.LoadRetail212Bytes(progression);
                    if (result.Training.CompletedFlagMask != policy.GetProperty("training_flag_mask").GetInt32())
                        throw new InvalidDataException("Training completion mask differs from the character policy.");
                }
                if (result.Skills.CostOf(0) != 0) throw new InvalidDataException("The starter skill must be free.");
                for (byte faction = 0; faction < 3; faction++)
                {
                    var kits = result.Armory.DefaultsForFaction(faction);
                    var grants = result.Armory.GrantsForFaction(faction);
                    if (kits?.Length != 5 || kits.Any(kit => kit.UpdateId != 1) ||
                        kits.Take(3).Any(kit => !result.Armory.HasValidPrimary(kit)) ||
                        kits.Skip(3).Any(kit => kit.Items.Any(id => id != -1)) || grants == null ||
                        grants.Skills[0] != 1u || grants.Skills.Skip(1).Any(word => word != 0))
                        throw new InvalidDataException("Armory conflicts with the character kit/starter-skill policy.");
                    bool Owned(int bit) => bit >= 0 && bit < 768 && (grants.AvailableItems[bit >> 5] & (1u << (bit & 31))) != 0;
                    if (kits.Take(3).SelectMany(kit => kit.Items).Where(item => item >= 0).Any(item => !Owned(item & 1023)))
                        throw new InvalidDataException("A starter kit item has no matching ownership bit.");
                    if (result.Skills.EquipmentOf(0, faction).Any(bit => !Owned(bit)))
                        throw new InvalidDataException("The Armory does not grant the starter skill's equipment.");
                }
                return result;
            }
            catch (Exception error) when (error is JsonException || error is KeyNotFoundException || error is InvalidOperationException ||
                error is FormatException || error is OverflowException || error is IndexOutOfRangeException)
            { throw new InvalidDataException("Invalid 2.12 character manifest/catalog schema.", error); }
        }

        private static void RequireIdentity(JsonElement root)
        {
            if (root.GetProperty("profile").GetString() != Name || root.GetProperty("application_id").GetInt32() != 20231 ||
                root.GetProperty("protocol_version").GetInt32() != 1793 || root.GetProperty("engine_sha256").GetString() != MagRetail212BootstrapProfile.Engine)
                throw new InvalidDataException("Catalog/profile target differs from the supported 2.12 character identity.");
            var sources = root.GetProperty("source_sha256");
            if (sources.EnumerateObject().Count() != MagRetail212BootstrapProfile.Sources.Count ||
                MagRetail212BootstrapProfile.Sources.Any(pair => sources.GetProperty(pair.Key).GetString() != pair.Value))
                throw new InvalidDataException("Unsupported 2.12 character resource identities.");
        }

        private static byte[] ReadCatalog(JsonElement root, string name, string profilePath, string path)
        {
            var catalog = root.GetProperty("catalogs").GetProperty(name);
            string file = catalog.GetProperty("file").GetString();
            if (string.IsNullOrEmpty(file) || file != Path.GetFileName(file) || file is "." or ".." ||
                string.IsNullOrEmpty(path) || !Path.IsPathFullyQualified(path) ||
                Path.GetFullPath(path) != Path.GetFullPath(Path.Combine(Path.GetDirectoryName(profilePath), file)))
                throw new InvalidDataException("Character catalog paths must match sibling manifest members.");
            byte[] bytes = MagRetail212BootstrapProfile.ReadBounded(path, 2 * 1024 * 1024, name);
            string digest = Convert.ToHexString(SHA256.HashData(bytes)).ToLowerInvariant();
            if (digest != catalog.GetProperty("sha256").GetString())
                throw new InvalidDataException("Character catalog content differs from its manifest SHA256.");
            using var data = JsonDocument.Parse(bytes);
            RequireIdentity(data.RootElement);
            return bytes;
        }
    }
}
