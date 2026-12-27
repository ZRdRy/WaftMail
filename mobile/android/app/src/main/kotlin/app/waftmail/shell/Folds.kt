package app.waftmail.shell

import android.app.Activity
import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.platform.LocalDensity
import androidx.window.layout.FoldingFeature
import androidx.window.layout.WindowInfoTracker
import app.waftmail.ui.Fold

/** Where the display of this window folds, in dp. Empty on one that does not, or while only its outer side is used. */
@Composable
fun rememberFolds(): List<Fold> {
    val activity: Activity = LocalActivity.current ?: return emptyList()
    val features by produceState(emptyList<FoldingFeature>(), activity) {
        WindowInfoTracker.getOrCreate(activity).windowLayoutInfo(activity).collect { value = it.displayFeatures.filterIsInstance<FoldingFeature>() }
    }
    val density = LocalDensity.current
    return with(density) {
        features.map {
            val isUpright = it.orientation == FoldingFeature.Orientation.VERTICAL
            Fold(
                (if (isUpright) it.bounds.left else it.bounds.top).toDp(), (if (isUpright) it.bounds.right else it.bounds.bottom).toDp(), isUpright,
                it.state == FoldingFeature.State.HALF_OPENED,
            )
        }
    }
}
