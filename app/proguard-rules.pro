# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile

# AndroidX inflates these preferences by their fully qualified XML names.
-keep class kittoku.osc.preference.custom.** extends androidx.preference.Preference {
    public <init>(android.content.Context, android.util.AttributeSet);
}

-keep class kittoku.osc.io.NativeClient { native <methods>; }
# JNI uses the callback interface and the concrete adapter's JVM method names.
-keep interface kittoku.osc.io.NativePlatform { *; }
-keepclassmembers class * implements kittoku.osc.io.NativePlatform {
    public <methods>;
}
