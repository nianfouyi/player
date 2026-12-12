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
    const windowOptions = WindowOptions(
      size: Size(1360, 820),
      minimumSize: Size(960, 600),
      center: true,
      backgroundColor: CinemaColors.canvas,
      skipTaskbar: false,
      titleBarStyle: TitleBarStyle.normal,
      title: 'AV Player — 离线日语 AI 字幕播放器',
    );
    await windowManager.waitUntilReadyToShow(windowOptions, () async {
      await windowManager.show();
      await windowManager.focus();
    });
  }

  final bridge = AvBridgeFactory.create();
  final controller = PlayerController(bridge: bridge);
  await controller.initialize();

  runApp(AvPlayerApp(controller: controller));
}
