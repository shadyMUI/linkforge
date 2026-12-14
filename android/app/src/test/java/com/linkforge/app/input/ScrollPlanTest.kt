package com.linkforge.app.input

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs

class ScrollPlanTest {
    private fun plan() = ScrollPlan(width = 1080f, height = 2400f, slop = 23f, margin = 132f)

    @Test
    fun aTinyStepNeverLooksLikeATap() {
        for (delta in listOf(1f, -1f, 3f, -8f)) {
            val plan = plan()
            plan.add(500f, 1200f, 0f, delta)
            val step = plan.next() as ScrollPlan.Step.Begin
            assertTrue("$delta", abs(step.toY - step.fromY) > 22f)
            assertEquals(step.fromX, step.toX, 0f)
        }
    }

    @Test
    fun partsOfAPixelAddUp() {
        val plan = plan()
        plan.add(500f, 1200f, 0f, 0.4f)
        assertNull(plan.next())
        assertFalse(plan.down)
        plan.add(500f, 1200f, 0f, 0.7f)
        assertTrue(plan.next() is ScrollPlan.Step.Begin)
    }

    @Test
    fun theContentMovesByExactlyTheWheelDistance() {
        val plan = plan()
        var content = 0f
        repeat(400) {
            plan.add(500f, 600f, 0f, 7f)
            while (true) {
                when (val step = plan.next()) {
                    null -> break
                    is ScrollPlan.Step.Begin -> content += step.toY - step.fromY - 23f
                    is ScrollPlan.Step.Move -> content += step.toY - step.fromY
                    ScrollPlan.Step.Lift -> Unit
                }
            }
        }
        assertEquals(2800f, content, 1f)
    }

    @Test
    fun theFingerStaysOnTheScreenAndBeginsAwayFromTheEdge() {
        val plan = plan()
        plan.add(2f, 2398f, 0f, 9000f)
        val begin = plan.next() as ScrollPlan.Step.Begin
        assertTrue(begin.fromX >= 132f)
        assertTrue(begin.fromY <= 2400f * 0.85f + 0.5f)
        assertEquals(2399f, begin.toY, 0f)
        assertEquals(ScrollPlan.Step.Lift, plan.next())
        assertTrue(plan.next() is ScrollPlan.Step.Begin)
    }

    @Test
    fun aDiagonalStepAtASideEdgeKeepsTheFingerDown() {
        val plan = plan()
        plan.add(948f, 1200f, 0f, 10f)
        plan.next()
        repeat(40) {
            plan.add(948f, 1200f, 9f, 10f)
            assertTrue(plan.next() is ScrollPlan.Step.Move)
        }
    }
}
