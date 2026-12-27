package app.waftmail.features.system

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.os.Build
import android.os.PersistableBundle
import app.waftmail.stores.Launch
import app.waftmail.stores.app
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** Keeps the app running, or starts it, for its work without a page. Android decides when, by how the app is used. */
class MailJob : JobService() {
    /** By number, for Android may start a job that was asked for anew before it stops the run this replaces. */
    private val runs = HashMap<Long, Job>()

    override fun onStartJob(params: JobParameters): Boolean {
        SystemWork.listen()
        runs[params.number] = app.scope.launch {
            val isDone = if (params.jobId == FINISH) Presence.finish() else Presence.receiveInBackground().let { true }
            jobFinished(params, !isDone)
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        runs.remove(params.number)?.cancel()
        return params.jobId == FINISH
    }

    companion object {
        private const val RECEIVE = 1
        private const val FINISH = 2
        private const val NUMBER = "number"
        private val JobParameters.number get() = extras.getLong(NUMBER)
        private val scheduler get() = app.context.getSystemService(JobScheduler::class.java)

        /** Looks for mail now and then from now on. Without a mailbox there is nothing to do at all. */
        fun receive() {
            if (app.accounts.isEmpty()) scheduler.cancelAll()
            else if (!Launch.isDemo && scheduler.getPendingJob(RECEIVE) == null) {
                scheduler.schedule(job(RECEIVE).setPeriodic(JobInfo.getMinPeriodMillis()).setRequiresBatteryNotLow(true).build())
            }
        }

        /** What the user did goes to the servers as soon as there is a network. */
        fun finish() {
            // At once, as long as the app has not asked for that too often today.
            val isTaken = Build.VERSION.SDK_INT >= 31 && scheduler.schedule(job(FINISH).setExpedited(true).build()) == JobScheduler.RESULT_SUCCESS
            if (!isTaken) scheduler.schedule(job(FINISH).build())
        }

        /** The same in a moment, in case the app does not live to leave the screen. */
        fun finishSoon() {
            scheduler.schedule(job(FINISH).setMinimumLatency(2_000).build())
        }

        private fun job(id: Int) = JobInfo.Builder(id, ComponentName(app.context, MailJob::class.java))
            .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY).setBackoffCriteria(10_000, JobInfo.BACKOFF_POLICY_EXPONENTIAL).setPersisted(true)
            .setExtras(PersistableBundle(1).apply { putLong(NUMBER, System.nanoTime()) })
    }
}
