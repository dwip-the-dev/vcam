# Keep JNI entry points referenced from native code.
-keep class com.dwip.vcam.engine.NativeEngine { *; }
-keepclasseswithmembernames class * { native <methods>; }
