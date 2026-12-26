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

# Profile files and Android preferences use the enum names as keys.
-keep enum kittoku.osc.preference.OscPrefKey { *; }
-keep class kittoku.osc.io.NativeClient { native <methods>; }
# Rust invokes this platform adapter by JVM name and signature.
-keep class kittoku.osc.control.Controller {
    public void connectSocket(java.lang.String,int);
    public byte[] startTls(java.lang.String,int);
    public int readNetwork(byte[],int);
    public void writeNetwork(byte[],int);
    public int openTunnel(byte[]);
    public boolean isStopping();
}
