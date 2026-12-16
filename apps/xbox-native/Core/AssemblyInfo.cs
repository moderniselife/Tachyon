using System.Runtime.CompilerServices;

// The tests call the helpers areas build on (GetAsync, PostAsync, ...).
[assembly: InternalsVisibleTo("Tachyon.Core.Tests")]
