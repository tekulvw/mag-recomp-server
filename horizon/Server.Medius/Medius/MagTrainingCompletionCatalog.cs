using System;
using System.IO;
using System.Text.Json;

namespace Server.Medius
{
    public sealed class MagTrainingCompletionCatalog
    {
        public byte CompletedFlagMask { get; private set; }
        public int ExperienceBonus { get; private set; }
        public MagProgressionCatalog Progression { get; private set; }
        /// <summary>True only for a rule bound to the 2.12 character profile's source identity. A 1793 MLS rewards
        /// Training only with such a rule; any other catalog leaves 1793 characters unchanged.</summary>
        public bool QualifiedFor1793 { get; private set; }
        public static MagTrainingCompletionCatalog Load(string path)
        {
            var progression = MagProgressionCatalog.Load(path, 20231);
            return FromDocument(File.ReadAllBytes(path), progression);
        }
        /// <summary>The rule in bytes the caller has already bound to its source (the 2.12 character profile).</summary>
        internal static MagTrainingCompletionCatalog LoadRetail212Bytes(byte[] bytes)
        {
            var result = FromDocument(bytes, MagProgressionCatalog.LoadBytes(bytes, 20231));
            result.QualifiedFor1793 = true;
            return result;
        }
        private static MagTrainingCompletionCatalog FromDocument(byte[] bytes, MagProgressionCatalog progression)
        {
            try
            {
                using var document = JsonDocument.Parse(bytes);
                byte mask = document.RootElement.GetProperty("training_completion").GetProperty("completed_flag_mask").GetByte();
                int bonus = document.RootElement.GetProperty("table").GetProperty("Training_ExperienceBonus").GetInt32();
                if (mask == 0 || (mask & (mask - 1)) != 0 || bonus <= 0)
                    throw new InvalidDataException("Invalid Training completion rule.");
                return new MagTrainingCompletionCatalog { CompletedFlagMask = mask, ExperienceBonus = bonus, Progression = progression };
            }
            catch (Exception e) when (e is JsonException || e is System.Collections.Generic.KeyNotFoundException || e is InvalidOperationException || e is FormatException || e is OverflowException)
            { throw new InvalidDataException("Invalid Training completion catalog.", e); }
        }
    }
}
