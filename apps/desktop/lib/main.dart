import 'dart:io';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:media_kit/media_kit.dart';
import 'package:window_manager/legacy.dart';

import 'app.dart';
import 'bridge/rust_bridge_client.dart';
import 'state/player_controller.dart';
import 'theme/cinema_theme.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  MediaKit.ensureInitialized();

  if (Platform.isMacOS) {
    await FilePicker.skipEntitlementsChecks();
  }

  if (Platform.isMacOS || Platform.isWindows || Platform.isLinux) {
    await windowManager.ensureInitialized();
    final windowOptions = WindowOptions(
      size: const Size(1280, 720),
      minimumSize: const Size(800, 450),
      center: true,
      backgroundColor: Platform.isMacOS
          ? Colors.transparent
          : CinemaColors.canvas,
      skipTaskbar: false,
      titleBarStyle:
          Platform.isMacOS ? TitleBarStyle.hidden : TitleBarStyle.normal,
      windowButtonVisibility: true,
      title: 'KotoSub',
    );
    await windowManager.waitUntilReadyToShow(windowOptions, () async {
      await windowManager.setPreventClose(true);
      await windowManager.show();
      await windowManager.focus();
    });
  }

  final bridge = AvBridgeFactory.create();
  final controller = PlayerController(bridge: bridge);
  await controller.initialize();

  runApp(AvPlayerApp(controller: controller));
}
