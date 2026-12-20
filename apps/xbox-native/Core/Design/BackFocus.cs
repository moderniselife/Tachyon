using System;
using System.Collections.Generic;

namespace Tachyon.Core.Design
{
    /// <summary>Which control had the gamepad cursor: what it is called, and which of the controls with that name.</summary>
    public sealed class FocusMark
    {
        public string Name { get; }
        public int Nth { get; }
        public FocusMark(string name, int nth) { Name = name; Nth = nth; }
    }

    /// <summary>
    /// Back returns to the card that was opened. A page is built again when it is shown (only some are kept),
    /// so the card can't be remembered itself: it is remembered by name ("Heat, 1995") and by which one of
    /// that name it was (the same title sits in two rows). The names are the controls' accessible names, in
    /// the order they sit on the page. The same idea as Android's rememberFocus and the web's restoreOnBack.
    /// </summary>
    public static class BackFocus
    {
        /// <summary>The mark for the control at <paramref name="index"/>, or null when it has no name to go by.</summary>
        public static FocusMark Mark(IReadOnlyList<string> names, int index)
        {
            if (names == null || index < 0 || index >= names.Count) return null;
            var name = names[index];
            if (string.IsNullOrWhiteSpace(name)) return null;
            var nth = 0;
            for (var i = 0; i < index; i++)
                if (string.Equals(names[i], name, StringComparison.Ordinal)) nth++;
            return new FocusMark(name, nth);
        }

        /// <summary>The index of the control to focus: the same name and the same place among them, else the first with that name, else -1.</summary>
        public static int Find(IReadOnlyList<string> names, FocusMark mark)
        {
            if (names == null || mark == null) return -1;
            var seen = 0;
            var first = -1;
            for (var i = 0; i < names.Count; i++)
            {
                if (!string.Equals(names[i], mark.Name, StringComparison.Ordinal)) continue;
                if (first < 0) first = i;
                if (seen == mark.Nth) return i;
                seen++;
            }
            return first;
        }
    }
}
