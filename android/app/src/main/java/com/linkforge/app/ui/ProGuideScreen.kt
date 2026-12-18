package com.linkforge.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.linkforge.app.R

private const val WINDOWS_COMMAND =
    "adb kill-server\n& \"\$env:LOCALAPPDATA\\LinkForge\\linkforge-daemon.exe\" enable-pro --dex .\\linkforge-shell.dex"

private const val SOURCE_COMMAND =
    ".\\target\\release\\linkforge-daemon.exe enable-pro --dex .\\android-shell-server\\build\\dex\\linkforge-shell.dex"

/** In-app guide for turning on Pro Mode from the phone and the PC. */
@Composable
fun ProGuideScreen(onClose: () -> Unit) {
    BackHandler(onBack = onClose)
    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .safeDrawingPadding()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 16.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedButton(
                onClick = onClose,
                modifier = Modifier.height(44.dp),
            ) {
                Text(stringResource(R.string.pro_back))
            }
            Spacer(modifier = Modifier.width(12.dp))
            Text(
                text = stringResource(R.string.pro_title),
                style = MaterialTheme.typography.headlineSmall,
                color = MaterialTheme.colorScheme.onBackground,
            )
        }
        Spacer(modifier = Modifier.height(14.dp))
        Text(
            text = stringResource(R.string.pro_intro),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        Spacer(modifier = Modifier.height(16.dp))
        GuideCard(
            title = stringResource(R.string.pro_shizuku_title),
            sub = stringResource(R.string.pro_shizuku_sub),
        ) {
            GuideSteps(
                listOf(
                    R.string.pro_shizuku_step1,
                    R.string.pro_shizuku_step2,
                    R.string.pro_shizuku_step3,
                ),
            )
            GuideTip(stringResource(R.string.pro_shizuku_tip))
        }

        Spacer(modifier = Modifier.height(12.dp))
        GuideCard(
            title = stringResource(R.string.pro_phone_title),
            sub = stringResource(R.string.pro_phone_sub),
        ) {
            GuideSteps(
                listOf(
                    R.string.pro_phone_step1,
                    R.string.pro_phone_step2,
                    R.string.pro_phone_step3,
                ),
            )
            GuideTip(stringResource(R.string.pro_phone_tip))
        }

        Spacer(modifier = Modifier.height(12.dp))
        GuideCard(
            title = stringResource(R.string.pro_pc_title),
            sub = stringResource(R.string.pro_pc_sub),
        ) {
            GuideSteps(
                listOf(
                    R.string.pro_pc_step1,
                    R.string.pro_pc_step2,
                    R.string.pro_pc_step3,
                    R.string.pro_pc_step4,
                ),
            )
            GuideCode(WINDOWS_COMMAND)
            GuideTip(stringResource(R.string.pro_pc_source))
            GuideCode(SOURCE_COMMAND)
        }

        Spacer(modifier = Modifier.height(12.dp))
        GuideCard(title = stringResource(R.string.pro_check_title)) {
            GuideBullets(
                listOf(
                    R.string.pro_check1,
                    R.string.pro_check2,
                    R.string.pro_check3,
                ),
            )
        }

        Spacer(modifier = Modifier.height(12.dp))
        GuideCard(title = stringResource(R.string.pro_faq_title)) {
            GuideFaq(R.string.pro_faq1_q, R.string.pro_faq1_a)
            GuideFaq(R.string.pro_faq2_q, R.string.pro_faq2_a)
            GuideFaq(R.string.pro_faq3_q, R.string.pro_faq3_a)
            GuideFaq(R.string.pro_faq4_q, R.string.pro_faq4_a)
        }
        Spacer(modifier = Modifier.height(24.dp))
    }
}

@Composable
private fun GuideCard(
    title: String,
    sub: String? = null,
    content: @Composable () -> Unit,
) {
    Card(
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surface,
        ),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleLarge,
                color = MaterialTheme.colorScheme.onSurface,
            )
            if (sub != null) {
                Text(
                    text = sub,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            content()
        }
    }
}

@Composable
private fun GuideSteps(ids: List<Int>) {
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        ids.forEachIndexed { index, id ->
            Row(verticalAlignment = Alignment.Top) {
                Text(
                    text = "${index + 1}.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.width(24.dp),
                )
                Text(
                    text = stringResource(id),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurface,
                    modifier = Modifier.weight(1f),
                )
            }
        }
    }
}

@Composable
private fun GuideBullets(ids: List<Int>) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        ids.forEach { id ->
            Row(verticalAlignment = Alignment.Top) {
                Text(
                    text = "•",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.width(18.dp),
                )
                Text(
                    text = stringResource(id),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurface,
                    modifier = Modifier.weight(1f),
                )
            }
        }
    }
}

@Composable
private fun GuideTip(text: String) {
    Surface(
        color = MaterialTheme.colorScheme.primary.copy(alpha = 0.1f),
        shape = RoundedCornerShape(10.dp),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Text(
            text = text,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.padding(12.dp),
        )
    }
}

@Composable
private fun GuideCode(command: String) {
    Surface(
        color = MaterialTheme.colorScheme.surfaceVariant,
        shape = RoundedCornerShape(10.dp),
        modifier = Modifier.fillMaxWidth(),
    ) {
        SelectionContainer {
            Text(
                text = command,
                style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                color = MaterialTheme.colorScheme.onSurface,
                modifier = Modifier.padding(12.dp),
            )
        }
    }
}

@Composable
private fun GuideFaq(question: Int, answer: Int) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            text = stringResource(question),
            style = MaterialTheme.typography.titleSmall,
            color = MaterialTheme.colorScheme.onSurface,
        )
        Text(
            text = stringResource(answer),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
