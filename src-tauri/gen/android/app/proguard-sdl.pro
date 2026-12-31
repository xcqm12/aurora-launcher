# SDL 3 Java 胶水（`app/src/main/java/org/libsdl/app/`，zlib，见该目录 NOTICE.txt）的 R8 保留规则。
#
# 为什么需要：`libSDL3.so` 是按**硬编码类名 + 方法名**回连 Java 的——67 个 `Java_org_libsdl_app_*`
# 符号靠 JNI 名字解析，Surface/回调还走 `Class.forName("org.libsdl.app.SDLActivity")` 与
# `GetMethodID`。R8 一旦改名或删「没人调」的方法，症状是原生层静默拿不到回调：窗口黑屏、
# 输入全无，而编译与打包一切正常。上游 android-project 的 `proguard-rules.pro` 里这段是逐条
# 列出来的（不是 `-keep class org.libsdl.app.**`），照搬以免我们自己猜漏。
#
# 本变体目前 `optimization { enable = false }`（见 `app/build.gradle.kts`：插件的 InvokeArgs 靠
# Gson 反射按字段名反序列化，压缩会静默拿到 null），所以这文件现在不起作用；写在这里是给
# 将来开 R8 的人留的一道已经核对过的闸门。

-keep,includedescriptorclasses,allowoptimization class org.libsdl.app.SDLActivity {
    java.lang.String nativeGetHint(java.lang.String); # Java-side doesn't use this, so it gets minified, but C-side still tries to register it
    java.lang.String clipboardGetText();
    boolean clipboardHasText();
    void clipboardSetText(java.lang.String);
    int createCustomCursor(int[], int, int, int, int);
    void destroyCustomCursor(int);
    android.app.Activity getContext();
    boolean getManifestEnvironmentVariables();
    android.view.Surface getNativeSurface();
    void initTouch();
    boolean isAndroidTV();
    boolean isChromebook();
    boolean isDeXMode();
    boolean isTablet();
    void manualBackButton();
    int messageboxShowMessageBox(int, java.lang.String, java.lang.String, int[], int[], java.lang.String[], int[]);
    void minimizeWindow();
    boolean openURL(java.lang.String);
    void requestPermission(java.lang.String, int);
    boolean showToast(java.lang.String, int, int, int, int);
    boolean sendMessage(int, int);
    boolean setActivityTitle(java.lang.String);
    boolean setCustomCursor(int);
    void setOrientation(int, int, boolean, java.lang.String);
    boolean setRelativeMouseEnabled(boolean);
    boolean setSystemCursor(int);
    void setWindowStyle(boolean);
    boolean shouldMinimizeOnFocusLoss();
    boolean showFileDialog(java.lang.String[], boolean, boolean, int);
    boolean showTextInput(int, int, int, int, int);
    boolean supportsRelativeMouse();
    int openFileDescriptor(java.lang.String, java.lang.String);
    boolean showFileDialog(java.lang.String[], boolean, int, java.lang.String, int);
    java.lang.String getPreferredLocales();
    java.lang.String formatLocale(java.util.Locale);
}

-keep,includedescriptorclasses,allowoptimization class org.libsdl.app.HIDDeviceManager {
    void closeDevice(int);
    boolean initialize(boolean, boolean);
    boolean openDevice(int);
    boolean readReport(int, byte[], boolean);
    int writeReport(int, byte[], boolean);
}

-keep,includedescriptorclasses,allowoptimization class org.libsdl.app.SDLAudioManager {
    void registerAudioDeviceCallback();
    void unregisterAudioDeviceCallback();
    void audioSetThreadPriority(boolean, int);
}

-keep,includedescriptorclasses,allowoptimization class org.libsdl.app.SDLControllerManager {
    void joystickSetSensorsEnabled(int, boolean);
    void pollInputDevices();
    void joystickSetLED(int, int, int, int);
    void pollHapticDevices();
    void hapticRun(int, float, int);
    void hapticRumble(int, float, float, int);
    void hapticStop(int);
}

# 我们的子类只重写 getLibraries()，但它同样是被 `startActivity` 用类名拉起来的入口，
# 改名等于 Intent.setClassName("com.aurora.launcher", "com.aurora.launcher.SdlMinecraftActivity") 失效。
-keep class com.aurora.launcher.SdlMinecraftActivity
