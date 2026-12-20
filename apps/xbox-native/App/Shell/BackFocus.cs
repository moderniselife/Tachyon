using System;
using System.Collections.Generic;
using Tachyon.Core.Design;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Shell
{
    /// <summary>
    /// Back puts the gamepad cursor on the card that was opened (Home, a category, My List, Search...), not on the
    /// bar. The rule (names and which of them) is Core's <see cref="Core.Design.BackFocus"/>; this walks the page.
    /// </summary>
    static class PageFocus
    {
        /// <summary>The focusable controls of a page, in the order they sit on it, with their accessible names.</summary>
        static List<Control> Controls(DependencyObject root, List<string> names)
        {
            var found = new List<Control>();
            if (root == null) return found;
            var stack = new Stack<DependencyObject>();
            stack.Push(root);
            while (stack.Count > 0)
            {
                var node = stack.Pop();
                var count = VisualTreeHelper.GetChildrenCount(node);
                // pushed backwards so the first child is walked first
                for (var i = count - 1; i >= 0; i--) stack.Push(VisualTreeHelper.GetChild(node, i));
                if (node is Control c && c.IsTabStop && c.IsEnabled && c.Visibility == Visibility.Visible)
                {
                    found.Add(c);
                    names.Add(NameOf(c));
                }
            }
            return found;
        }

        static string NameOf(Control c)
        {
            var name = AutomationProperties.GetName(c);
            if (string.IsNullOrEmpty(name) && c is ContentControl cc && cc.Content is string s) name = s;
            return name ?? "";
        }

        /// <summary>What has the cursor now, as a mark; null when there is none or it has no name.</summary>
        public static FocusMark Capture(DependencyObject page)
        {
            var focused = FocusManager.GetFocusedElement() as Control;
            if (page == null || focused == null) return null;
            var names = new List<string>();
            var controls = Controls(page, names);
            return BackFocus.Mark(names, controls.IndexOf(focused));
        }

        /// <summary>
        /// Puts the cursor back, trying for a few seconds (a page that is built again fills in as its data arrives).
        /// Gives up when another page is shown meanwhile.
        /// </summary>
        public static void RestoreSoon(Frame frame, FocusMark mark)
        {
            if (frame == null || mark == null) return;
            var page = frame.Content;
            var tries = 0;
            var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(120) };
            timer.Tick += (s, e) =>
            {
                tries++;
                if (!ReferenceEquals(frame.Content, page) || tries > 25 || Try(page as DependencyObject, mark)) timer.Stop();
            };
            timer.Start();
        }

        static bool Try(DependencyObject page, FocusMark mark)
        {
            if (page == null) return false;
            var names = new List<string>();
            var controls = Controls(page, names);
            var at = BackFocus.Find(names, mark);
            return at >= 0 && controls[at].Focus(FocusState.Programmatic);
        }
    }
}
