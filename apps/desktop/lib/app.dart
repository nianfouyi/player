import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import 'pages/player_page.dart';
import 'state/player_controller.dart';
import 'theme/cinema_theme.dart';

class AvPlayerApp extends StatelessWidget {
  const AvPlayerApp({super.key, required this.controller});

  final PlayerController controller;

  @override
  Widget build(BuildContext context) {
    return ChangeNotifierProvider<PlayerController>.value(
      value: controller,
      child: MaterialApp(
        title: 'AV Player — 离线日语 AI 字幕播放器',
        debugShowCheckedModeBanner: false,
        themeMode: ThemeMode.dark,
        darkTheme: buildCinemaDarkTheme(),
        theme: buildCinemaDarkTheme(),
        home: const PlayerPage(),
      ),
    );
  }
}
