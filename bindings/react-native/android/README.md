# Android TurboModule Integration

Links `libcadmustera_ffi.so` built for Android ABIs (`aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`, `i686-linux-android`) with the React Native TurboModule Java/Kotlin & JNI bridge.

Keep all parsing off the JS and UI threads, and pass asset references rather than copying large binary buffers across JNI whenever possible.
