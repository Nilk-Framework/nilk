package dev.nilk.plugins.imagepicker

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.media.ExifInterface
import android.net.Uri
import android.os.Build
import android.os.ext.SdkExtensions
import android.provider.MediaStore
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.Executors

/**
 * nilk-image-picker on Android: the system photo picker (or GET_CONTENT on
 * devices without it), and the camera app writing to [CaptureProvider].
 * Images are decoded, turned upright, scaled and re-encoded as JPEG off the
 * main thread.
 */
class ImagePickerPlugin : NilkPlugin {
    override val channel = "nilk.image_picker"
    private lateinit var host: NilkPluginHost
    private val worker = Executors.newSingleThreadExecutor()

    /** The call waiting for the picker or the camera. */
    private var waiting: Waiting? = null

    private class Waiting(val call: NilkCall, val method: String, val options: Options)

    private class Options(val maxWidth: Int?, val maxHeight: Int?, val quality: Int, val limit: Int)

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    override fun onCall(call: NilkCall) {
        val method = call.method
        if (method !in listOf("pick_image", "pick_images", "take_photo")) {
            return call.error("unimplemented", "nilk.image_picker has no $method")
        }
        if (waiting != null) return call.error("busy", "a picker is already showing")
        val activity = host.activity ?: return call.error("no_activity", "no activity to show it from")
        val options = Options(
            call.arg<Long?>("max_width")?.toInt(),
            call.arg<Long?>("max_height")?.toInt(),
            call.arg<Long>("quality").toInt(),
            (call.arg<Long?>("limit") ?: 1L).toInt(),
        )
        val intent = if (method == "take_photo") cameraIntent(call) ?: return else pickerIntent(method, options)
        waiting = Waiting(call, method, options)
        try {
            activity.startActivityForResult(intent, REQUEST)
        } catch (e: ActivityNotFoundException) {
            waiting = null
            if (method == "take_photo") call.error("no_camera", "no camera app")
            else call.error("no_picker", "no app to pick photos with")
        } catch (e: SecurityException) {
            waiting = null
            call.error("camera_permission", e.toString())
        }
    }

    private fun pickerIntent(method: String, options: Options): Intent {
        val many = method == "pick_images"
        return if (hasPhotoPicker()) {
            Intent(MediaStore.ACTION_PICK_IMAGES).apply {
                type = "image/*" // no videos
                if (many) {
                    val most = MediaStore.getPickImagesMaxLimit()
                    val limit = if (options.limit in 1..most) options.limit else most
                    // The picker takes only limits above 1.
                    if (limit > 1) putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, limit)
                }
            }
        } else {
            Intent(Intent.ACTION_GET_CONTENT).apply {
                type = "image/*"
                addCategory(Intent.CATEGORY_OPENABLE)
                if (many) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
            }
        }
    }

    private fun hasPhotoPicker(): Boolean =
        Build.VERSION.SDK_INT >= 33 ||
            (Build.VERSION.SDK_INT >= 30 && SdkExtensions.getExtensionVersion(Build.VERSION_CODES.R) >= 2)

    /** The camera intent, or null after failing [call]. */
    private fun cameraIntent(call: NilkCall): Intent? {
        val ctx = host.context
        // An app that declares CAMERA must hold it to use the camera app.
        val declared = ctx.packageManager
            .getPackageInfo(ctx.packageName, PackageManager.GET_PERMISSIONS)
            .requestedPermissions?.contains(Manifest.permission.CAMERA) == true
        if (declared && ctx.checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            call.error(
                "camera_permission",
                "the app declares android.permission.CAMERA, so it must be granted first " +
                    "(nilk_permissions::request(Permission::Camera))",
            )
            return null
        }
        CaptureProvider.file(ctx).apply { parentFile?.mkdirs(); delete() }
        return Intent(MediaStore.ACTION_IMAGE_CAPTURE).apply {
            putExtra(MediaStore.EXTRA_OUTPUT, CaptureProvider.uri(ctx))
            addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode != REQUEST) return false
        val w = waiting ?: return true
        waiting = null
        val ctx = host.context
        val uris: List<Uri> = when {
            resultCode != Activity.RESULT_OK -> emptyList()
            w.method == "take_photo" ->
                if (CaptureProvider.file(ctx).length() > 0) listOf(CaptureProvider.uri(ctx)) else emptyList()
            else -> {
                val clip = data?.clipData
                if (clip != null) (0 until clip.itemCount).map { clip.getItemAt(it).uri }
                else listOfNotNull(data?.data)
            }
        }
        worker.execute {
            try {
                if (w.method == "pick_images") {
                    val limit = if (w.options.limit > 0) w.options.limit else Int.MAX_VALUE
                    w.call.success(uris.take(limit).mapNotNull { load(it, w.options) })
                } else {
                    w.call.success(uris.firstOrNull()?.let { load(it, w.options) })
                }
            } catch (e: Exception) {
                w.call.error("decode", e.toString())
            } finally {
                if (w.method == "take_photo") CaptureProvider.file(ctx).delete()
            }
        }
        return true
    }

    /** The image at [uri] as an upright, scaled JPEG; null if it doesn't decode. */
    private fun load(uri: Uri, options: Options): Map<String, Any>? {
        val resolver = host.context.contentResolver
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
        val orientation = try {
            resolver.openInputStream(uri)?.use {
                ExifInterface(it).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
            } ?: ExifInterface.ORIENTATION_NORMAL
        } catch (e: Exception) {
            ExifInterface.ORIENTATION_NORMAL
        }
        val turned = orientation in listOf(
            ExifInterface.ORIENTATION_ROTATE_90, ExifInterface.ORIENTATION_ROTATE_270,
            ExifInterface.ORIENTATION_TRANSPOSE, ExifInterface.ORIENTATION_TRANSVERSE,
        )
        // Upright size, and the scale that fits it in the options' box.
        val (w, h) = if (turned) bounds.outHeight to bounds.outWidth else bounds.outWidth to bounds.outHeight
        val scale = minOf(
            1.0,
            options.maxWidth?.let { it.toDouble() / w } ?: 1.0,
            options.maxHeight?.let { it.toDouble() / h } ?: 1.0,
        )
        // Decode at the largest power-of-2 reduction that stays at or above the target.
        var sample = 1
        while (scale * sample * 2 <= 1.0) sample *= 2
        val decoded = resolver.openInputStream(uri)?.use {
            BitmapFactory.decodeStream(it, null, BitmapFactory.Options().apply { inSampleSize = sample })
        } ?: return null
        val outW = maxOf(1, Math.round(w * scale).toInt())
        val matrix = Matrix()
        when (orientation) {
            ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> matrix.setScale(-1f, 1f)
            ExifInterface.ORIENTATION_ROTATE_180 -> matrix.setRotate(180f)
            ExifInterface.ORIENTATION_FLIP_VERTICAL -> matrix.setScale(1f, -1f)
            ExifInterface.ORIENTATION_TRANSPOSE -> { matrix.setRotate(90f); matrix.postScale(-1f, 1f) }
            ExifInterface.ORIENTATION_ROTATE_90 -> matrix.setRotate(90f)
            ExifInterface.ORIENTATION_TRANSVERSE -> { matrix.setRotate(-90f); matrix.postScale(-1f, 1f) }
            ExifInterface.ORIENTATION_ROTATE_270 -> matrix.setRotate(-90f)
        }
        // The decoded bitmap, turned, is (turned ? h : w)/sample wide; scale it to outW.
        val decodedUprightW = if (turned) decoded.height else decoded.width
        val s = outW.toFloat() / decodedUprightW
        matrix.postScale(s, s)
        val upright = Bitmap.createBitmap(decoded, 0, 0, decoded.width, decoded.height, matrix, true)
        if (upright !== decoded) decoded.recycle()
        val out = ByteArrayOutputStream()
        upright.compress(Bitmap.CompressFormat.JPEG, options.quality, out)
        val result = mapOf(
            "bytes" to out.toByteArray(),
            "mime" to "image/jpeg",
            "width" to upright.width,
            "height" to upright.height,
        )
        upright.recycle()
        return result
    }

    private companion object {
        const val REQUEST = 0x4e49 // "NI"
    }
}

/**
 * Serves one file, `cache/nilk_image_picker/capture.jpg`, for the camera
 * app to write the photo to. Not exported: the camera app gets a grant for
 * the one URI.
 */
class CaptureProvider : android.content.ContentProvider() {
    companion object {
        fun file(ctx: android.content.Context) = File(ctx.cacheDir, "nilk_image_picker/capture.jpg")
        fun uri(ctx: android.content.Context): Uri =
            Uri.parse("content://${ctx.packageName}.nilk.image_picker/capture.jpg")
    }

    override fun onCreate() = true

    override fun getType(uri: Uri) = "image/jpeg"

    override fun openFile(uri: Uri, mode: String): android.os.ParcelFileDescriptor {
        val ctx = context ?: throw java.io.FileNotFoundException()
        if (uri.lastPathSegment != "capture.jpg") throw java.io.FileNotFoundException(uri.toString())
        val file = file(ctx)
        file.parentFile?.mkdirs()
        return android.os.ParcelFileDescriptor.open(file, android.os.ParcelFileDescriptor.parseMode(mode))
    }

    override fun query(
        uri: Uri, projection: Array<out String>?, selection: String?,
        selectionArgs: Array<out String>?, sortOrder: String?,
    ): android.database.Cursor {
        val cols = projection ?: arrayOf(
            android.provider.OpenableColumns.DISPLAY_NAME, android.provider.OpenableColumns.SIZE,
        )
        val file = context?.let { file(it) }
        val row = cols.map {
            when (it) {
                android.provider.OpenableColumns.DISPLAY_NAME -> "capture.jpg"
                android.provider.OpenableColumns.SIZE -> file?.length() ?: 0L
                else -> null
            }
        }
        return android.database.MatrixCursor(cols, 1).apply { addRow(row) }
    }

    override fun insert(uri: Uri, values: android.content.ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?) = 0
    override fun update(
        uri: Uri, values: android.content.ContentValues?, selection: String?, selectionArgs: Array<out String>?,
    ) = 0
}
