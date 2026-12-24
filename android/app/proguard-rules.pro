# JNA finds these by reflection, and UniFFI's bindings are built on JNA.
-dontwarn java.awt.*
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-keep class dev.rustbrowser.ffi.** { *; }

# Rust exports a function under this exact name.
-keep class dev.rustbrowser.engine.NativeSurface { native <methods>; }
