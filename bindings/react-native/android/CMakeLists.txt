cmake_minimum_required(VERSION 3.13)
project(rn-cadmustera CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# Built by scripts/build-android.sh. Gradle packages it from jniLibs.
set(FFI_LIB ${CMAKE_CURRENT_SOURCE_DIR}/src/main/jniLibs/${ANDROID_ABI}/libcadmustera_ffi.so)
if(NOT EXISTS ${FFI_LIB})
  message(FATAL_ERROR "${FFI_LIB} is missing. In the Cadmustera repository, run scripts/build-android.sh; "
    "or set reactNativeArchitectures to the ABIs you built.")
endif()

add_library(cadmustera_ffi SHARED IMPORTED)
# Rust sets no SONAME; without this, the path on the build machine would be linked.
set_target_properties(cadmustera_ffi PROPERTIES IMPORTED_LOCATION ${FFI_LIB} IMPORTED_NO_SONAME TRUE)

add_library(rn-cadmustera SHARED src/main/cpp/rn-cadmustera.cpp)
target_include_directories(rn-cadmustera PRIVATE src/main/cpp/include)
target_link_libraries(rn-cadmustera cadmustera_ffi)
