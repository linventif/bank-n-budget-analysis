package io.github.linventif.bks

import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.drawable.Drawable

/** Two plain colours, one per half. The page covers everything but the system bars. */
class Bars : Drawable() {
    var top = 0
    var bottom = 0
    private val paint = Paint()

    override fun draw(canvas: Canvas) {
        val middle = bounds.exactCenterY()
        paint.color = top
        canvas.drawRect(bounds.left.toFloat(), bounds.top.toFloat(), bounds.right.toFloat(), middle, paint)
        paint.color = bottom
        canvas.drawRect(bounds.left.toFloat(), middle, bounds.right.toFloat(), bounds.bottom.toFloat(), paint)
    }

    override fun setAlpha(alpha: Int) = Unit
    override fun setColorFilter(filter: ColorFilter?) = Unit

    @Deprecated("Deprecated in Java")
    override fun getOpacity() = PixelFormat.OPAQUE
}
