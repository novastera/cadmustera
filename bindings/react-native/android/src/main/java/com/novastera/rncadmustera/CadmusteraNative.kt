package com.novastera.rncadmustera

/** The C ABI, through `rn-cadmustera.cpp`. Strings are UTF-8 bytes. Calls block. */
internal object CadmusteraNative {
  init {
    System.loadLibrary("rn-cadmustera")
  }

  /** Returns the code of `cadmustera.h`; `out[0]` is the JSON, or the error message. */
  @JvmStatic
  external fun extractFile(path: ByteArray, options: ByteArray, out: Array<ByteArray?>): Int

  @JvmStatic
  external fun extractToDir(
    path: ByteArray,
    outDir: ByteArray,
    options: ByteArray,
    out: Array<ByteArray?>,
  ): Int
}
