import Cocoa
import FlutterMacOS

class MainFlutterWindow: NSWindow {
  static weak var sharedChromeChannel: FlutterMethodChannel?
  private var chromeChannel: FlutterMethodChannel?

  override func awakeFromNib() {
    let flutterViewController = FlutterViewController()
    let windowFrame = self.frame
    self.contentViewController = flutterViewController
    self.setFrame(windowFrame, display: true)

    // Bright Apple macOS 26 Light Liquid Glass frameless window (slim 28px native traffic-light band)
    self.titlebarAppearsTransparent = true
    self.titleVisibility = .hidden
    self.styleMask.insert(.fullSizeContentView)
    self.appearance = NSAppearance(named: .aqua)
    self.isOpaque = false
    self.backgroundColor = .clear
    flutterViewController.backgroundColor = .clear

    if let contentView = self.contentView {
      let visualEffectView = NSVisualEffectView(frame: contentView.bounds)
      visualEffectView.autoresizingMask = [.width, .height]
      visualEffectView.blendingMode = .behindWindow
      visualEffectView.material = .underWindowBackground
      visualEffectView.state = .active
      contentView.addSubview(visualEffectView, positioned: .below, relativeTo: nil)
    }

    RegisterGeneratedPlugins(registry: flutterViewController)

    // Sync native macOS traffic-light button visibility and graceful quit handshake with Flutter.
    let channel = FlutterMethodChannel(
      name: "kotosub/window_chrome",
      binaryMessenger: flutterViewController.engine.binaryMessenger
    )
    self.chromeChannel = channel
    MainFlutterWindow.sharedChromeChannel = channel

    channel.setMethodCallHandler { [weak self] call, result in
      guard let self = self else {
        result(nil)
        return
      }
      if call.method == "setTrafficLightsVisible",
         let args = call.arguments as? [String: Any],
         let visible = args["visible"] as? Bool {
        DispatchQueue.main.async {
          let targetAlpha: CGFloat = visible ? 1.0 : 0.0
          NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = 0.18
            for btnType in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] {
              if let button = self.standardWindowButton(btnType) {
                button.animator().alphaValue = targetAlpha
                button.isEnabled = visible
              }
            }
          }
        }
        result(nil)
      } else if call.method == "markReadyToQuit" {
        AppDelegate.isReadyToQuit = true
        result(nil)
      } else {
        result(FlutterMethodNotImplemented)
      }
    }

    super.awakeFromNib()
  }
}
