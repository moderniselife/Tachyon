# RespringRepro

Recreates the drawing that restarted iPhones when rotated in Tachyon.

1. Open `RespringRepro.xcodeproj` in Xcode.
2. Plug in your iPhone, pick it as the destination and press Run. If Xcode complains about
   signing, choose your team under the target's Signing & Capabilities.
3. Rotate the phone. It should restart the home screen. Save anything open first.
4. To compare, turn on "Use the fix" before rotating.

It needs a real iPhone: the Simulator has no memory limit and did not show the fault.

**Rule:** never stack `.shadow` modifiers to make an outline. Draw it into one picture with `Canvas`.

**Status:** not yet run on a phone. If it does not restart the phone, it is missing something
Tachyon had (its font, poster images or navigation links).
