# Apple apps: drawing that can restart an iPhone

## Never stack shadows to make an outline

**What happened (December 2026).** Rotating an iPhone anywhere the Top 10 numbers had been drawn
restarted its home screen, every time. iOS killed `backboardd`, the system process that draws the
screen, at its memory limit (about 3.4 GB). Tachyon itself stayed near 310 MB and left no crash
log, so it looked like the whole phone's fault.

**Cause.** The numbers got their outline from four `.shadow` modifiers, one on top of another, on
very large text. Each shadow wraps everything before it. Found by opening parts of Home one at a
time on the phone (iPhone, iOS 27.0.1): the Top 10 row restarted it, the same row without the
shadows did not. Why the system's memory grows without limit on rotation is not known.

**Reproduce it.** Only on a real iPhone; the Simulator has no memory limit and did not show it.
Put this on a scrolling page, then rotate the phone. It restarts the home screen.

```swift
ScrollView(.horizontal) {
    LazyHStack {
        ForEach(1...10, id: \.self) { n in
            Text("\(n)")
                .font(.system(size: 200, weight: .heavy))
                .foregroundStyle(.black)
                .shadow(color: .white.opacity(0.5), radius: 0, x: 2, y: 0)
                .shadow(color: .white.opacity(0.5), radius: 0, x: -2, y: 0)
                .shadow(color: .white.opacity(0.5), radius: 0, x: 0, y: 2)
                .shadow(color: .white.opacity(0.5), radius: 0, x: 0, y: -2)
        }
    }
}
```

This is the code Tachyon had, reduced. The reduced form itself has not been run on a phone.

**Do instead.** Draw the outline and the fill into one picture with `Canvas` (see `RankNumeral`
in `apps/apple/Shared/ChartsViews.swift`).

**Guard.** `RenderingRulesTests` fails if any Swift file in `apps/apple` puts one `.shadow`
directly after another.
