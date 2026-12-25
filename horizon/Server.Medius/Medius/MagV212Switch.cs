using System;
using System.IO;

namespace Server.Medius
{
    /// <summary>A 2.12 lobby feature that is on unless its environment variable says 0.</summary>
    public static class MagV212Switch
    {
        /// <summary>Unset, empty or <c>1</c>: on. <c>0</c>: off. Anything else is refused at startup.</summary>
        public static bool OnUnlessZero(string variable, Func<string, string> environment)
        {
            string value = environment(variable)?.Trim();
            if (string.IsNullOrEmpty(value) || value == "1") return true;
            if (value == "0") return false;
            throw new InvalidDataException($"{variable} must be 0 or 1 (unset means 1).");
        }
    }
}
