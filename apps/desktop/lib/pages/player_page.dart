import 'dart:async';
import 'dart:io';
import 'dart:ui';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:provider/provider.dart';
import 'package:window_manager/legacy.dart';

import '../state/player_controller.dart';
import '../theme/cinema_theme.dart';
import '../widgets/liquid_glass.dart';
import '../widgets/model_onboarding_dialog.dart';
import '../widgets/player_controls_bar.dart';
import '../widgets/recent_videos_dialog.dart';
import '../widgets/transcript_sidebar.dart';
import '../widgets/video_stage.dart';

/// Main desktop cinema workspace integrating:
/// - Ultra-slim 28px auto-hiding top Liquid Glass title bar (hover top edge to reveal)
/// - Edge-to-edge drag-and-drop `VideoStage` + bilingual subtitle overlay
/// - Proximity-only floating `PlayerControlsBar` (appears only when mouse moves near bottom)
/// - Collapsible right `TranscriptSidebar` (closed by default)
/// - Silent keyboard seek (`←`/`→` without popping up the seek bar) & instant Boss Key
class PlayerPage extends StatefulWidget {
  const PlayerPage({super.key});

  @override
  State<PlayerPage> createState() => _PlayerPageState();
}

class _PlayerPageState extends State<PlayerPage> with WindowListener {
  static const MethodChannel _windowChromeChannel =
      MethodChannel('kotosub/window_chrome');

  final FocusNode _shortcutFocusNode = FocusNode(debugLabel: 'player_shortcuts');
  Timer? _topHideTimer;
  Timer? _bottomHideTimer;

  bool _topZoneHovered = false;
  bool _bottomZoneHovered = false;
  bool _isInteractingWithBottomChrome = false;
  bool? _lastTrafficLightsVisible;
  bool _isExiting = false;

  @override
  void initState() {
    super.initState();
    if (Platform.isMacOS || Platform.isWindows || Platform.isLinux) {
      windowManager.addListener(this);
    }
    if (Platform.isMacOS) {
      _windowChromeChannel.setMethodCallHandler(_handleNativeChromeCall);
    }
  }

  Future<dynamic> _handleNativeChromeCall(MethodCall call) async {
    if (call.method == 'prepareForQuit') {
      _isExiting = true;
      await context.read<PlayerController>().shutdownForExit();
      return true;
    }
    return null;
  }

  @override
  Future<void> onWindowClose() async {
    if (_isExiting) return;
    _isExiting = true;
    final controller = context.read<PlayerController>();
    await controller.shutdownForExit();
    if (Platform.isMacOS) {
      try {
        await _windowChromeChannel.invokeMethod<void>('markReadyToQuit');
      } catch (_) {}
    }
    try {
      await windowManager.setPreventClose(false);
    } catch (_) {}
    await windowManager.destroy();
  }

  void _syncTrafficLights(bool visible) {
    if (!Platform.isMacOS || _lastTrafficLightsVisible == visible) return;
    _lastTrafficLightsVisible = visible;
    _windowChromeChannel.invokeMethod<void>(
      'setTrafficLightsVisible',
      <String, Object>{'visible': visible},
    ).catchError((_) {});
  }

  @override
  void dispose() {
    if (Platform.isMacOS || Platform.isWindows || Platform.isLinux) {
      windowManager.removeListener(this);
    }
    if (Platform.isMacOS) {
      _windowChromeChannel.setMethodCallHandler(null);
    }
    _topHideTimer?.cancel();
    _bottomHideTimer?.cancel();
    _shortcutFocusNode.dispose();
    super.dispose();
  }

  void _onTopZoneHoverChanged(bool hovered) {
    _topHideTimer?.cancel();
    if (hovered) {
      if (!_topZoneHovered) {
        setState(() => _topZoneHovered = true);
      }
    } else {
      _topHideTimer = Timer(const Duration(milliseconds: 220), () {
        if (mounted && _topZoneHovered) {
          setState(() => _topZoneHovered = false);
        }
      });
    }
  }

  void _onBottomZoneHoverChanged(bool hovered) {
    _bottomHideTimer?.cancel();
    if (hovered) {
      if (!_bottomZoneHovered) {
        setState(() => _bottomZoneHovered = true);
      }
    } else {
      _bottomHideTimer = Timer(const Duration(milliseconds: 300), () {
        if (mounted && _bottomZoneHovered && !_isInteractingWithBottomChrome) {
          setState(() => _bottomZoneHovered = false);
        }
      });
    }
  }

  void _onBottomInteractionChanged(bool interacting) {
    _isInteractingWithBottomChrome = interacting;
    if (interacting) {
      _bottomHideTimer?.cancel();
      if (!_bottomZoneHovered) {
        setState(() => _bottomZoneHovered = true);
      }
    } else {
      _bottomHideTimer?.cancel();
      _bottomHideTimer = Timer(const Duration(milliseconds: 300), () {
        if (mounted && !_isInteractingWithBottomChrome) {
          setState(() => _bottomZoneHovered = false);
        }
      });
    }
  }

  Future<void> _pickVideoFile() async {
    PlatformFile? picked;
    try {
      picked = await FilePicker.pickFile(
        dialogTitle: '选择日语本地视频文件',
        type: FileType.custom,
        allowedExtensions: const [
          'mp4',
          'mkv',
          'mov',
          'avi',
          'webm',
          'ts',
          'm2ts',
          'm4v',
          'flv',
          'wmv',
        ],
      );
    } catch (_) {
      picked = null;
    }

    final path = picked?.path;
    if (path == null || path.isEmpty || !mounted) return;
    await context.read<PlayerController>().openVideo(path);
  }

  void _openModelManager() {
    ModelOnboardingDialog.show(context);
  }

  void _openRecentVideos() {
    RecentVideosDialog.show(context);
  }

  bool _isTextInputFocused() {
    final focusContext = FocusManager.instance.primaryFocus?.context;
    if (focusContext == null) return false;
    if (focusContext.widget is EditableText) return true;
    return focusContext.findAncestorWidgetOfExactType<EditableText>() != null;
  }

  KeyEventResult _handleKeyEvent(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent) return KeyEventResult.ignored;

    final controller = context.read<PlayerController>();
    final key = event.logicalKey;
    final keyboard = HardwareKeyboard.instance;

    // Boss Key: Escape or Cmd+Shift+H (macOS) / Ctrl+Shift+H (Windows/Linux)
    final isBossCombo = key == LogicalKeyboardKey.keyH &&
        keyboard.isShiftPressed &&
        (keyboard.isMetaPressed || keyboard.isControlPressed);
    if (key == LogicalKeyboardKey.escape || isBossCombo) {
      controller.triggerBossKey();
      return KeyEventResult.handled;
    }

    // Never hijack typing keys while the user is searching or editing transcript text.
    if (_isTextInputFocused()) {
      return KeyEventResult.ignored;
    }

    if (key == LogicalKeyboardKey.space) {
      controller.togglePlayPause();
      return KeyEventResult.handled;
    }
    // Silent seek: never pop up the bottom progress bar on fast-forward/rewind
    // unless the user moves the pointer near the bottom control area.
    if (key == LogicalKeyboardKey.arrowLeft) {
      controller.seekRelative(const Duration(seconds: -5));
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.arrowRight) {
      controller.seekRelative(const Duration(seconds: 5));
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.bracketLeft) {
      controller.adjustOffsetMs(-100);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.bracketRight) {
      controller.adjustOffsetMs(100);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyS &&
        !keyboard.isMetaPressed &&
        !keyboard.isControlPressed) {
      controller.toggleSidebar();
      return KeyEventResult.handled;
    }

    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) {
    final controller = context.watch<PlayerController>();
    final titleBarVisible =
        !controller.isFullscreen && (!controller.hasMedia || _topZoneHovered);
    final bottomBarVisible = controller.hasMedia &&
        (_bottomZoneHovered || _isInteractingWithBottomChrome);
    _syncTrafficLights(titleBarVisible);

    return Focus(
      focusNode: _shortcutFocusNode,
      autofocus: true,
      onKeyEvent: _handleKeyEvent,
      child: Scaffold(
        backgroundColor: Colors.transparent,
        body: DecoratedBox(
          decoration: BoxDecoration(
            gradient: LinearGradient(
              begin: Alignment.topLeft,
              end: Alignment.bottomRight,
              colors: [
                CinemaColors.windowCanvas,
                const Color(0x90DCEBFF),
                const Color(0x88DFF7F0),
              ],
            ),
          ),
          child: Stack(
            fit: StackFit.expand,
            children: [
              // 1. Edge-to-Edge Main Theater Stage + Collapsible Floating Transcript Sheet
              Row(
                children: [
                  Expanded(
                    child: Stack(
                      fit: StackFit.expand,
                      children: [
                        VideoStage(
                          controlsVisible: bottomBarVisible,
                          onPickVideoFile: _pickVideoFile,
                          onOpenModelManager: _openModelManager,
                          onStageTap: () {
                            if (!_shortcutFocusNode.hasFocus) {
                              _shortcutFocusNode.requestFocus();
                            }
                            controller.togglePlayPause();
                          },
                        ),

                        // Bottom Proximity Hover Zone + Compact Floating Liquid Glass OSC
                        if (controller.hasMedia)
                          Positioned(
                            bottom: 0,
                            left: 0,
                            right: 0,
                            height: 112,
                            child: MouseRegion(
                              opaque: false,
                              onEnter: (_) => _onBottomZoneHoverChanged(true),
                              onHover: (_) => _onBottomZoneHoverChanged(true),
                              onExit: (_) => _onBottomZoneHoverChanged(false),
                              child: Align(
                                alignment: Alignment.bottomCenter,
                                child: PlayerControlsBar(
                                  visible: bottomBarVisible,
                                  onOpenModelManager: _openModelManager,
                                  onInteractionChanged:
                                      _onBottomInteractionChanged,
                                ),
                              ),
                            ),
                          ),
                      ],
                    ),
                  ),

                  // Animated Collapsible Floating Liquid Glass Transcript Sheet (356px)
                  AnimatedContainer(
                    duration: const Duration(milliseconds: 220),
                    curve: Curves.easeOutCubic,
                    width: controller.isSidebarOpen ? 356 : 0,
                    child: ClipRect(
                      child: OverflowBox(
                        alignment: Alignment.centerLeft,
                        minWidth: 356,
                        maxWidth: 356,
                        child: controller.isSidebarOpen
                            ? Padding(
                                padding: EdgeInsets.fromLTRB(
                                  4,
                                  titleBarVisible ? 34 : 10,
                                  10,
                                  10,
                                ),
                                child: const TranscriptSidebar(),
                              )
                            : const SizedBox.shrink(),
                      ),
                    ),
                  ),
                ],
              ),

              // 2. Top Proximity Hover Zone + Ultra-Slim 28px Auto-Hiding Liquid Glass Titlebar
              if (!controller.isFullscreen)
                Positioned(
                  top: 0,
                  left: 0,
                  right: 0,
                  height: 44,
                  child: MouseRegion(
                    opaque: false,
                    onEnter: (_) => _onTopZoneHoverChanged(true),
                    onHover: (_) => _onTopZoneHoverChanged(true),
                    onExit: (_) => _onTopZoneHoverChanged(false),
                    child: Align(
                      alignment: Alignment.topCenter,
                      child: _SlimAutoHideTitleBar(
                        visible: titleBarVisible,
                        onPickVideoFile: _pickVideoFile,
                        onOpenRecentVideos: _openRecentVideos,
                        onOpenModelManager: _openModelManager,
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Ultra-slim 28px auto-hiding Liquid Glass title bar:
/// - Aligned cleanly with macOS's 28px native traffic-light strip (zero overlap into video)
/// - Appears smoothly when pointer moves to the top edge, disappears completely during playback
/// - Preserves an invisible top drag handle even when hidden
class _SlimAutoHideTitleBar extends StatelessWidget {
  const _SlimAutoHideTitleBar({
    required this.visible,
    required this.onPickVideoFile,
    required this.onOpenRecentVideos,
    required this.onOpenModelManager,
  });

  final bool visible;
  final VoidCallback onPickVideoFile;
  final VoidCallback onOpenRecentVideos;
  final VoidCallback onOpenModelManager;

  @override
  Widget build(BuildContext context) {
    final controller = context.watch<PlayerController>();
    final cfg = controller.config;
    final leftInset = Platform.isMacOS ? 74.0 : 8.0;
    final titleText = controller.hasMedia
        ? (controller.session?.fileName ?? 'KotoSub')
        : 'KotoSub';

    return SizedBox(
      height: 28,
      width: double.infinity,
      child: Stack(
        fit: StackFit.expand,
        children: [
          // Always-active invisible top window drag area (works even when bar is hidden)
          Positioned.fill(
            child: DragToMoveArea(child: const SizedBox.expand()),
          ),

          // Auto-hiding slim 28px Liquid Glass bar
          IgnorePointer(
            ignoring: !visible,
            child: AnimatedOpacity(
              opacity: visible ? 1.0 : 0.0,
              duration: const Duration(milliseconds: 180),
              curve: Curves.easeOutCubic,
              child: ClipRect(
                child: BackdropFilter(
                  filter: ImageFilter.blur(sigmaX: 24, sigmaY: 24),
                  child: Container(
                    height: 28,
                    decoration: BoxDecoration(
                      color: Colors.white.withAlpha(182),
                      border: const Border(
                        bottom: BorderSide(
                          color: CinemaColors.borderSubtle,
                          width: 0.65,
                        ),
                      ),
                    ),
                    child: Stack(
                      fit: StackFit.expand,
                      children: [
                        // Keep draggable inside the visible bar too
                        Positioned.fill(
                          child: DragToMoveArea(child: const SizedBox.expand()),
                        ),

                        // Centered video filename
                        Positioned.fill(
                          child: IgnorePointer(
                            child: Padding(
                              padding: EdgeInsets.only(
                                left: leftInset + 56,
                                right: 116,
                              ),
                              child: Center(
                                child: Text(
                                  titleText,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: const TextStyle(
                                    fontSize: 11.5,
                                    fontWeight: FontWeight.w600,
                                    color: CinemaColors.textPrimary,
                                    letterSpacing: 0.1,
                                  ),
                                ),
                              ),
                            ),
                          ),
                        ),

                        // Left open-file & recent-history icons (strictly inside 28px bar)
                        if (controller.hasMedia)
                          Positioned(
                            left: leftInset,
                            top: 0,
                            bottom: 0,
                            child: Center(
                              child: Row(
                                mainAxisSize: MainAxisSize.min,
                                children: [
                                  LiquidGlassIconButton(
                                    icon: Icons.folder_open_rounded,
                                    tooltip: '打开本地视频',
                                    size: 22,
                                    iconSize: 13.5,
                                    onTap: onPickVideoFile,
                                  ),
                                  const SizedBox(width: 2),
                                  LiquidGlassIconButton(
                                    icon: Icons.history_rounded,
                                    tooltip: '最近播放',
                                    size: 22,
                                    iconSize: 13.5,
                                    onTap: onOpenRecentVideos,
                                  ),
                                ],
                              ),
                            ),
                          ),

                        // Right utility icons (strictly inside 28px bar)
                        Positioned(
                          right: 8,
                          top: 0,
                          bottom: 0,
                          child: Center(
                            child: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                LiquidGlassIconButton(
                                  icon: Icons.visibility_off_outlined,
                                  tooltip: cfg.incognitoMode
                                      ? '无痕模式：已开启（不保存历史与缓存）'
                                      : '无痕模式',
                                  size: 22,
                                  iconSize: 13.5,
                                  active: cfg.incognitoMode,
                                  activeColor: CinemaColors.violet,
                                  onTap: controller.toggleIncognito,
                                ),
                                const SizedBox(width: 2),
                                LiquidGlassIconButton(
                                  icon: Icons.shield_moon_outlined,
                                  tooltip:
                                      '老板键：静音暂停并最小化 (Esc / Cmd+Shift+H)',
                                  size: 22,
                                  iconSize: 13.5,
                                  onTap: controller.triggerBossKey,
                                ),
                                const SizedBox(width: 2),
                                LiquidGlassIconButton(
                                  icon: Icons.memory_rounded,
                                  tooltip: controller.isRecommendedBundleReady
                                      ? '模型管家（离线模型已就绪）'
                                      : '模型管家（推荐模型尚未全部下载）',
                                  size: 22,
                                  iconSize: 13.5,
                                  badgeColor:
                                      controller.isRecommendedBundleReady
                                          ? null
                                          : CinemaColors.amber,
                                  onTap: onOpenModelManager,
                                ),
                                const SizedBox(width: 2),
                                LiquidGlassIconButton(
                                  icon: Icons.view_sidebar_outlined,
                                  tooltip: controller.isSidebarOpen
                                      ? '收起台词侧边栏 (S)'
                                      : '展开台词侧边栏 (S)',
                                  size: 22,
                                  iconSize: 13.5,
                                  active: controller.isSidebarOpen,
                                  activeColor: CinemaColors.emerald,
                                  onTap: controller.toggleSidebar,
                                ),
                              ],
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}
