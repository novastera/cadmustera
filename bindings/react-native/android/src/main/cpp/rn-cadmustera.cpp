// JNI side of CadmusteraNative.kt. Strings cross as UTF-8 bytes: JNI's own string
// functions use "modified UTF-8", which breaks characters outside the BMP.
#include <jni.h>

#include <cstring>
#include <string>

#include "cadmustera.h"

namespace {

// NUL-terminated copy of a byte array.
std::string toString(JNIEnv* env, jbyteArray array) {
  std::string out(static_cast<size_t>(env->GetArrayLength(array)), '\0');
  env->GetByteArrayRegion(array, 0, static_cast<jsize>(out.size()), reinterpret_cast<jbyte*>(out.data()));
  return out;
}

// Copies a string of the library, and frees it. Null when there is none, or no memory.
jbyteArray takeBytes(JNIEnv* env, char* string) {
  if (string == nullptr) {
    return nullptr;
  }
  const auto length = static_cast<jsize>(std::strlen(string));
  jbyteArray array = env->NewByteArray(length);
  if (array != nullptr) {
    env->SetByteArrayRegion(array, 0, length, reinterpret_cast<const jbyte*>(string));
  }
  cadmustera_free_string(string);
  return array;
}

// Puts the JSON or the error message into `out[0]`, and returns the code.
jint settle(JNIEnv* env, int32_t code, char* json, char* error, jobjectArray out) {
  jbyteArray text = takeBytes(env, code == 0 ? json : error);
  cadmustera_free_string(code == 0 ? error : json);
  if (!env->ExceptionCheck()) {
    env->SetObjectArrayElement(out, 0, text);
  }
  return code;
}

}  // namespace

extern "C" JNIEXPORT jint JNICALL Java_com_novastera_rncadmustera_CadmusteraNative_extractFile(
    JNIEnv* env, jclass, jbyteArray path, jbyteArray options, jobjectArray out) {
  char* json = nullptr;
  char* error = nullptr;
  const int32_t code =
      cadmustera_extract_file_json(toString(env, path).c_str(), toString(env, options).c_str(), &json, &error);
  return settle(env, code, json, error, out);
}

extern "C" JNIEXPORT jint JNICALL Java_com_novastera_rncadmustera_CadmusteraNative_extractToDir(
    JNIEnv* env, jclass, jbyteArray path, jbyteArray outDir, jbyteArray options, jobjectArray out) {
  char* json = nullptr;
  char* error = nullptr;
  const int32_t code = cadmustera_extract_to_dir_json(
      toString(env, path).c_str(), toString(env, outDir).c_str(), toString(env, options).c_str(), &json, &error);
  return settle(env, code, json, error, out);
}
