# GeckoView brings its own rules.

# JNA finds these by reflection, and UniFFI's bindings are built on JNA.
-dontwarn java.awt.*
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-keep class dev.rustbrowser.ffi.** { *; }
