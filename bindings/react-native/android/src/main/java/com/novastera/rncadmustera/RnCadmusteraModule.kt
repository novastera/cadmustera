package com.novastera.rncadmustera

import com.facebook.react.bridge.Promise
import com.facebook.react.bridge.ReactApplicationContext
import com.facebook.react.module.annotations.ReactModule
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException

@ReactModule(name = RnCadmusteraModule.NAME)
class RnCadmusteraModule(reactContext: ReactApplicationContext) :
  NativeRnCadmusteraSpec(reactContext) {

  // One thread: documents wait for each other instead of adding up their memory.
  private val executor = Executors.newSingleThreadExecutor()

  override fun getName() = NAME

  override fun extractDocument(fileUri: String, optionsJson: String, promise: Promise) =
    run(promise) { out ->
      CadmusteraNative.extractFile(fileUri.toByteArray(), optionsJson.toByteArray(), out)
    }

  override fun extractToDirectory(
    fileUri: String,
    outDir: String,
    optionsJson: String,
    promise: Promise,
  ) = run(promise) { out ->
    CadmusteraNative.extractToDir(
      fileUri.toByteArray(),
      outDir.toByteArray(),
      optionsJson.toByteArray(),
      out,
    )
  }

  private fun run(promise: Promise, extract: (Array<ByteArray?>) -> Int) {
    try {
      executor.execute {
        try {
          val out = arrayOfNulls<ByteArray>(1)
          val code = extract(out)
          val text = out[0]?.toString(Charsets.UTF_8)
          if (code == 0 && text != null) {
            promise.resolve(text)
          } else {
            promise.reject(errorCode(code), text ?: "unknown error")
          }
        } catch (e: Throwable) {
          // Also a missing native library or a result too large for memory:
          // uncaught, both would end the app.
          promise.reject("extraction_failed", e.message ?: e.toString(), e)
        }
      }
    } catch (e: RejectedExecutionException) {
      promise.reject("extraction_failed", "the module was shut down", e)
    }
  }

  override fun invalidate() {
    executor.shutdown()
    super.invalidate()
  }

  companion object {
    const val NAME = "RnCadmustera"

    /** The return codes of `cadmustera.h`. */
    private fun errorCode(code: Int) =
      when (code) {
        1 -> "invalid_argument"
        2 -> "invalid_options"
        4 -> "serialization_failed"
        else -> "extraction_failed"
      }
  }
}
