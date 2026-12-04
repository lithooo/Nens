package com.mynotch.companion

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.animation.DecelerateInterpolator
import kotlin.math.roundToInt

/**
 * Borderless iOS/NotchNook-inspired capsule slider with smooth touch height expansion
 * and crisp haptic feedback at step boundaries.
 */
class AppleCapsuleSliderView(context: Context) : View(context) {
    var progress: Int = 50
        set(value) {
            val clamped = value.coerceIn(0, 100)
            if (field != clamped) {
                field = clamped
                invalidate()
            }
        }

    var accentColor: Int = Color.parseColor("#F8FAFC")
        set(value) {
            field = value
            invalidate()
        }

    var onProgressLive: ((Int) -> Unit)? = null
    var onProgressCommit: ((Int) -> Unit)? = null

    private var expandFraction = 0f
    private var dragging = false
    private var lastHapticStep = -1
    private var expandAnim: ValueAnimator? = null

    private val trackPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(46, 255, 255, 255)
        style = Paint.Style.FILL
    }
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
    }
    private val rect = RectF()

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val desiredH = (resources.displayMetrics.density * 32f).roundToInt()
        val w = MeasureSpec.getSize(widthMeasureSpec)
        setMeasuredDimension(w, resolveSize(desiredH, heightMeasureSpec))
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val d = resources.displayMetrics.density
        val padX = 2f * d
        val w = (width - padX * 2f).coerceAtLeast(10f)
        val restH = 8f * d
        val activeH = 16f * d
        val curH = restH + (activeH - restH) * expandFraction
        val cy = height * 0.5f
        val top = cy - curH * 0.5f
        val bot = cy + curH * 0.5f
        val rad = curH * 0.5f

        rect.set(padX, top, padX + w, bot)
        canvas.drawRoundRect(rect, rad, rad, trackPaint)

        val frac = (progress / 100f).coerceIn(0f, 1f)
        val fillW = (w * frac).coerceAtLeast(curH)
        fillPaint.color = accentColor
        rect.set(padX, top, (padX + fillW).coerceAtMost(padX + w), bot)
        canvas.drawRoundRect(rect, rad, rad, fillPaint)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (!isEnabled) return false
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                parent?.requestDisallowInterceptTouchEvent(true)
                dragging = true
                lastHapticStep = progress / 5
                animateExpand(1f)
                updateFromTouchX(event.x)
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                if (dragging) {
                    updateFromTouchX(event.x)
                }
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (dragging) {
                    dragging = false
                    parent?.requestDisallowInterceptTouchEvent(false)
                    animateExpand(0f)
                    onProgressCommit?.invoke(progress)
                }
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    private fun updateFromTouchX(x: Float) {
        val d = resources.displayMetrics.density
        val padX = 2f * d
        val w = (width - padX * 2f).coerceAtLeast(10f)
        val ratio = ((x - padX) / w).coerceIn(0f, 1f)
        val next = (ratio * 100f).roundToInt().coerceIn(0, 100)
        if (next != progress) {
            progress = next
            val step = next / 5
            if (step != lastHapticStep || next == 0 || next == 100) {
                lastHapticStep = step
                val flag = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1 && (next == 0 || next == 100)) {
                    HapticFeedbackConstants.KEYBOARD_PRESS
                } else {
                    HapticFeedbackConstants.CLOCK_TICK
                }
                performHapticFeedback(flag)
            }
            onProgressLive?.invoke(next)
        }
    }

    private fun animateExpand(target: Float) {
        expandAnim?.cancel()
        expandAnim = ValueAnimator.ofFloat(expandFraction, target).apply {
            duration = 160L
            interpolator = DecelerateInterpolator()
            addUpdateListener {
                expandFraction = it.animatedValue as Float
                invalidate()
            }
            start()
        }
    }
}
