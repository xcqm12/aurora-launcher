package com.aurora.launcher

import android.app.Activity
import android.os.Bundle
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView

/**
 * 进程内渲染的试验田：Kotlin 只管把 Surface 交下去，建 EGL、开线程、画帧全在 Rust。
 * 游戏真正接管时也是这个形状——LWJGL 的 GLFW 后端要自己持有 EGLDisplay / EGLContext，
 * 所以不能借 GLSurfaceView 的现成上下文。
 */
class MinecraftActivity : Activity(), SurfaceHolder.Callback {
  companion object {
    init {
      System.loadLibrary("aurora_launcher_lib")
    }

    @JvmStatic external fun nativeSurfaceCreated(surface: Surface)
    @JvmStatic external fun nativeSurfaceChanged(width: Int, height: Int)
    @JvmStatic external fun nativeSurfaceDestroyed()
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    val view = SurfaceView(this)
    view.holder.addCallback(this)
    setContentView(view)
  }

  override fun surfaceCreated(holder: SurfaceHolder) {
    nativeSurfaceCreated(holder.surface)
  }

  override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
    nativeSurfaceChanged(width, height)
  }

  override fun surfaceDestroyed(holder: SurfaceHolder) {
    nativeSurfaceDestroyed()
  }
}
