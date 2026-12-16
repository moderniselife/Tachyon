import Foundation
import CoreGraphics
import ImageIO

/// How dark the layer over artwork must be for white text on it to stay readable (WCAG 4.5:1), the
/// same rule as the Android app. White text needs the light behind it at or under ~0.16 relative
/// luminance; a layer of opacity `a` over art of luminance `L` leaves `L·(1−a)`. Dark art gets a
/// light touch, bright (white) art a heavy one.
public enum ArtContrast {
    public static let min = 0.35
    public static let max = 0.88
    static let target = 0.16

    public static func scrim(forLuminance l: Double) -> Double {
        if l <= target { return min }
        return Swift.min(Swift.max(1 - target / l, min), max)
    }

    /// Relative luminance (sRGB, WCAG) of one pixel, channels 0...255.
    public static func luminance(r: UInt8, g: UInt8, b: UInt8) -> Double {
        func ch(_ v: UInt8) -> Double {
            let c = Double(v) / 255
            return c <= 0.03928 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b)
    }

    /// The brightest of the average and the 75th percentile: a bright patch under text counts.
    public static func of(_ values: [Double]) -> Double {
        guard !values.isEmpty else { return 0 }
        let s = values.sorted()
        return Swift.max(s.reduce(0, +) / Double(s.count), s[(s.count * 3) / 4])
    }

    /// The scrim for an image's bytes, read from a 24-pixel copy; `max` when it can't be read.
    public static func scrim(forImageData data: Data) -> Double {
        guard let src = CGImageSourceCreateWithData(data as CFData, nil),
              let img = CGImageSourceCreateThumbnailAtIndex(src, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways: true,
                  kCGImageSourceThumbnailMaxPixelSize: 24,
              ] as CFDictionary)
        else { return max }
        let w = img.width, h = img.height
        var px = [UInt8](repeating: 0, count: w * h * 4)
        guard let ctx = CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                  space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
        else { return max }
        ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
        var ls: [Double] = []
        ls.reserveCapacity(w * h)
        for i in stride(from: 0, to: px.count, by: 4) {
            ls.append(luminance(r: px[i], g: px[i + 1], b: px[i + 2]))
        }
        return scrim(forLuminance: of(ls))
    }
}
