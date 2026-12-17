using System.ComponentModel;
using System.Runtime.CompilerServices;

namespace Tachyon.Core
{
    /// <summary>Base for the small view models in Core: raises PropertyChanged when a value changes.</summary>
    public abstract class Observable : INotifyPropertyChanged
    {
        public event PropertyChangedEventHandler PropertyChanged;

        /// <summary>Raises PropertyChanged for a value computed from others.</summary>
        protected void Notify(string name) => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));

        protected bool Set<T>(ref T field, T value, [CallerMemberName] string name = null)
        {
            if (Equals(field, value)) return false;
            field = value;
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
            return true;
        }
    }
}
