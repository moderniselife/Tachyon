using QRCoder;

namespace Tachyon.Core
{
    /// <summary>A QR code as rows of dark/light squares (no quiet zone; the screen adds it), for the sign-in screen to draw.</summary>
    public static class QrMatrix
    {
        public static bool[][] Encode(string text)
        {
            using (var gen = new QRCodeGenerator())
            using (var data = gen.CreateQrCode(text, QRCodeGenerator.ECCLevel.M))
            {
                var m = data.ModuleMatrix;   // includes a 4-square quiet zone of light squares on every side
                const int quiet = 4;
                var n = m.Count - 2 * quiet;
                var rows = new bool[n][];
                for (var y = 0; y < n; y++)
                {
                    rows[y] = new bool[n];
                    for (var x = 0; x < n; x++) rows[y][x] = m[y + quiet][x + quiet];
                }
                return rows;
            }
        }
    }
}
