import Cocoa
import FlutterMacOS

@main
class AppDelegate: FlutterAppDelegate {
  static var isReadyToQuit: Bool = false
  private var isTerminatingGracefully: Bool = false

  override func applicationDidFinishLaunching(_ notification: Notification) {
    if let iconPath = Bundle.main.path(forResource: "AppIcon", ofType: "icns"),
       let iconImage = NSImage(contentsOfFile: iconPath) {
      NSApp.applicationIconImage = iconImage
    } else if let iconImage = NSImage(named: "AppIcon") {
      NSApp.applicationIconImage = iconImage
    }
    super.applicationDidFinishLaunching(notification)
  }

  override func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    if AppDelegate.isReadyToQuit {
      return .terminateNow
    }
    if isTerminatingGracefully {
      return .terminateLater
    }
    guard let channel = MainFlutterWindow.sharedChromeChannel else {
      return .terminateNow
    }

    isTerminatingGracefully = true
    var replied = false
    let finishTermination = {
      if replied { return }
      replied = true
      AppDelegate.isReadyToQuit = true
      NSApp.reply(toApplicationShouldTerminate: true)
    }

    channel.invokeMethod("prepareForQuit", arguments: nil) { _ in
      DispatchQueue.main.async {
        finishTermination()
      }
    }

    // Safety fallback so Cmd+Q can never hang if Flutter is unresponsive.
    DispatchQueue.main.asyncAfter(deadline: .now() + 3.0) {
      finishTermination()
    }
    return .terminateLater
  }

  override func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
    return true
  }

  override func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool {
    return true
  }
}
