import SwiftUI

@main
struct RespringReproApp: App {
    var body: some Scene { WindowGroup { ReproView() } }
}

/// Rebuilds Tachyon's Top 10 row as it was when rotating the iPhone restarted it
/// (iPhone, iOS 27.0.1, December 2026).
struct ReproView: View {
    @State private var fixed = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                Text(fixed ? "Fixed version: rotate, nothing should happen." : "Rotate your iPhone. This should respring it.")
                    .font(.title2.bold())
                Toggle("Use the fix", isOn: $fixed)
                Text("Top 10").font(.headline)
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .bottom, spacing: 4) {
                        ForEach(1...10, id: \.self) { n in
                            HStack(alignment: .bottom, spacing: n >= 10 ? -5 : -19) {
                                Numeral(n: n, height: 162, fixed: fixed)
                                RoundedRectangle(cornerRadius: 8)
                                    .fill(Color(hue: Double(n) / 11, saturation: 0.5, brightness: 0.6))
                                    .frame(width: 108, height: 162)
                            }
                        }
                    }
                    .padding(.vertical, 14)
                }
                .scrollClipDisabled()
                Color.clear.frame(height: 700)
            }
            .padding()
        }
        .background(Color.black.ignoresSafeArea())
        .preferredColorScheme(.dark)
    }
}

struct Numeral: View {
    let n: Int
    let height: CGFloat
    let fixed: Bool

    var body: some View {
        let size = height * 1.12
        let w = max(1.5, height / 90)
        let number = Text("\(n)").font(.system(size: size, weight: .heavy)).tracking(-size * 0.06)
        Group {
            if fixed {
                // The outline and the fill are painted into one picture.
                number
                    .foregroundColor(.clear)
                    .overlay {
                        Canvas { context, canvas in
                            let centre = CGPoint(x: canvas.width / 2, y: canvas.height / 2)
                            let outline = context.resolve(number.foregroundColor(.white))
                            context.drawLayer { layer in
                                layer.opacity = 0.55
                                for (dx, dy) in [(1.0, 0.0), (-1, 0), (0, 1), (0, -1)] {
                                    layer.draw(outline, at: CGPoint(x: centre.x + dx * w, y: centre.y + dy * w), anchor: .center)
                                }
                            }
                            context.draw(context.resolve(number.foregroundColor(.black)), at: centre, anchor: .center)
                        }
                        .padding(-size * 0.12)
                    }
            } else {
                // THE CULPRIT: shadows stacked on each other to fake an outline.
                number
                    .foregroundStyle(.black)
                    .shadow(color: .white.opacity(0.5), radius: 0, x: w, y: 0)
                    .shadow(color: .white.opacity(0.5), radius: 0, x: -w, y: 0)
                    .shadow(color: .white.opacity(0.5), radius: 0, x: 0, y: w)
                    .shadow(color: .white.opacity(0.5), radius: 0, x: 0, y: -w)
            }
        }
        .fixedSize()
        .frame(height: height, alignment: .bottomTrailing)
        .offset(y: height * 0.12)
    }
}
