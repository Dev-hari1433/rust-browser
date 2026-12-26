package dev.rustbrowser.device

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.RectF
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.Image
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.util.Size
import android.view.Surface
import android.view.TextureView
import android.view.WindowManager
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.NotFoundException
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer

/**
 * Shows what the camera sees until there is a QR code in it. The pictures never leave the memory
 * of this class. Needs the camera permission.
 */
class CodeCamera(
    context: Context,
    private val onCode: (String) -> Unit,
    private val onFailed: () -> Unit,
) : TextureView(context), TextureView.SurfaceTextureListener {
    private val cameras = context.getSystemService(CameraManager::class.java)
    private val thread = HandlerThread("codes").apply { start() }
    private val worker = Handler(thread.looper)
    private val reader = MultiFormatReader().apply { setHints(mapOf(DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE))) }
    private var camera: CameraDevice? = null
    private var pictures: ImageReader? = null
    private var size = Size(1280, 720)
    private var turned = 90
    private var isOver = false

    init {
        surfaceTextureListener = this
    }

    /** Gives the camera back. The view is of no use afterwards. */
    fun close() {
        isOver = true
        worker.post {
            camera?.close()
            pictures?.close()
            camera = null
            pictures = null
            thread.quitSafely()
        }
    }

    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
        try {
            open(texture)
            fit(width, height)
        } catch (error: CameraAccessException) {
            fail(error)
        } catch (error: RuntimeException) {
            // Without the permission, or with a camera that is none.
            fail(error)
        }
    }

    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) = fit(width, height)

    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
        close()
        return true
    }

    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) = Unit

    @SuppressLint("MissingPermission") // Whoever shows this view has asked for it.
    private fun open(texture: SurfaceTexture) {
        val ids = cameras.cameraIdList
        fun facing(id: String) = cameras.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING)
        val id = ids.firstOrNull { facing(it) == CameraCharacteristics.LENS_FACING_BACK } ?: ids.firstOrNull()
            ?: return fail(IllegalStateException("There is no camera"))
        val facts = cameras.getCameraCharacteristics(id)
        turned = facts.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90
        val sizes = facts.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)?.getOutputSizes(ImageFormat.YUV_420_888).orEmpty()
        // Large enough for a code on a poster, and small enough to look at many a second.
        sizes.filter { it.width in 640..1920 }.minByOrNull { Math.abs(it.width * it.height - 1280 * 720) }?.let { size = it }
        texture.setDefaultBufferSize(size.width, size.height)
        val pictures = ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 2)
        this.pictures = pictures
        pictures.setOnImageAvailableListener({ source ->
            val picture = try {
                source.acquireLatestImage()
            } catch (_: IllegalStateException) {
                null
            }
            picture?.use(::look)
        }, worker)
        val shown = Surface(texture)
        cameras.openCamera(
            id,
            object : CameraDevice.StateCallback() {
                override fun onOpened(device: CameraDevice) {
                    if (isOver) return device.close()
                    camera = device
                    try {
                        watch(device, shown, pictures.surface)
                    } catch (error: CameraAccessException) {
                        fail(error)
                    } catch (error: IllegalStateException) {
                        fail(error)
                    }
                }

                override fun onDisconnected(device: CameraDevice) = device.close()

                override fun onError(device: CameraDevice, error: Int) {
                    device.close()
                    fail(IllegalStateException("The camera has the error $error"))
                }
            },
            worker,
        )
    }

    @Suppress("DEPRECATION") // Its replacement starts with Android 9.
    private fun watch(device: CameraDevice, vararg targets: Surface) {
        val request = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
            targets.forEach(::addTarget)
            set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
        }
        device.createCaptureSession(
            targets.toList(),
            object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(session: CameraCaptureSession) {
                    try {
                        if (!isOver) session.setRepeatingRequest(request.build(), null, worker)
                    } catch (error: CameraAccessException) {
                        fail(error)
                    } catch (_: IllegalStateException) {
                        // Closed in the same moment.
                    }
                }

                override fun onConfigureFailed(session: CameraCaptureSession) =
                    fail(IllegalStateException("The camera refuses these sizes"))
            },
            worker,
        )
    }

    private fun look(picture: Image) {
        if (isOver) return
        val plane = picture.planes[0]
        val brightness = ByteArray(plane.buffer.remaining()).also(plane.buffer::get)
        val source = PlanarYUVLuminanceSource(
            brightness, plane.rowStride, brightness.size / plane.rowStride,
            0, 0, picture.width, minOf(picture.height, brightness.size / plane.rowStride), false,
        )
        val code = try {
            reader.decodeWithState(BinaryBitmap(HybridBinarizer(source))).text
        } catch (_: NotFoundException) {
            return
        } finally {
            reader.reset()
        }
        if (code.isNullOrBlank()) return
        isOver = true
        post { onCode(code) }
    }

    /** Fills the view without stretching the picture, however the phone is held. */
    private fun fit(width: Int, height: Int) {
        if (width == 0 || height == 0) return
        @Suppress("DEPRECATION") // Its replacement starts with Android 11.
        val rotation = context.getSystemService(WindowManager::class.java).defaultDisplay.rotation
        // The picture already stands as it does when the phone is held upright.
        val (across, down) = if (turned % 180 != 0) size.height to size.width else size.width to size.height
        val view = RectF(0f, 0f, width.toFloat(), height.toFloat())
        val matrix = Matrix()
        if (rotation % 2 == 0) {
            val scale = maxOf(view.width() / across, view.height() / down)
            // The view stretches the picture to its size. This takes that back, and then fills it.
            matrix.setScale(across * scale / width, down * scale / height, view.centerX(), view.centerY())
        } else {
            val picture = RectF(0f, 0f, across.toFloat(), down.toFloat())
            picture.offset(view.centerX() - picture.centerX(), view.centerY() - picture.centerY())
            matrix.setRectToRect(view, picture, Matrix.ScaleToFit.FILL)
            val scale = maxOf(view.height() / across, view.width() / down)
            matrix.postScale(scale, scale, view.centerX(), view.centerY())
        }
        matrix.postRotate(-90f * rotation, view.centerX(), view.centerY())
        setTransform(matrix)
    }

    private fun fail(error: Exception) {
        Log.w("RustBrowser", "The camera cannot look for codes", error)
        if (isOver) return
        isOver = true
        post(onFailed)
    }
}
