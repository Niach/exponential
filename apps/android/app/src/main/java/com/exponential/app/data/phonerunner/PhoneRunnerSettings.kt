package com.exponential.app.data.phonerunner

import android.content.Context
import android.content.SharedPreferences
import at.exponential.phonerunner.ffi.RunnerLimits
import dagger.hilt.android.qualifiers.ApplicationContext
import java.util.UUID
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * #EXP-2746: the phone runner's persisted state: the switch and the limits
 * (`defaults`), the active model, this install's stable device id and the
 * accounts whose eNet install is bound to that device row ([boundAccounts]:
 * their `installs.register` carries the deviceId, PhoneRunnerBinding).
 */
@Singleton
class PhoneRunnerSettings @Inject constructor(@ApplicationContext context: Context) {
    private val prefs: SharedPreferences = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    data class Limits(
        val enabled: Boolean = PhoneRunnerCopy.Defaults.ENABLED,
        val onlyWhileCharging: Boolean = PhoneRunnerCopy.Defaults.ONLY_WHILE_CHARGING,
        val minBatteryPercent: Int = PhoneRunnerCopy.Defaults.MIN_BATTERY_PERCENT,
        val pauseWhenHot: Boolean = PhoneRunnerCopy.Defaults.PAUSE_WHEN_HOT,
    ) {
        fun record(): RunnerLimits = PhoneRunnerPayloads.limits(enabled, onlyWhileCharging, minBatteryPercent, pauseWhenHot)
    }

    private val _limits = MutableStateFlow(read())
    val limits: StateFlow<Limits> = _limits.asStateFlow()

    private val _activeModel = MutableStateFlow(prefs.getString(KEY_ACTIVE, null))
    val activeModel: StateFlow<String?> = _activeModel.asStateFlow()

    private fun read() = Limits(
        enabled = prefs.getBoolean(KEY_ENABLED, PhoneRunnerCopy.Defaults.ENABLED),
        onlyWhileCharging = prefs.getBoolean(KEY_CHARGING, PhoneRunnerCopy.Defaults.ONLY_WHILE_CHARGING),
        minBatteryPercent = prefs.getInt(KEY_MIN_BATTERY, PhoneRunnerCopy.Defaults.MIN_BATTERY_PERCENT),
        pauseWhenHot = prefs.getBoolean(KEY_HOT, PhoneRunnerCopy.Defaults.PAUSE_WHEN_HOT),
    )

    fun update(change: (Limits) -> Limits) {
        val next = synchronized(this) { change(_limits.value).also { _limits.value = it } }
        prefs.edit()
            .putBoolean(KEY_ENABLED, next.enabled)
            .putBoolean(KEY_CHARGING, next.onlyWhileCharging)
            .putInt(KEY_MIN_BATTERY, next.minBatteryPercent)
            .putBoolean(KEY_HOT, next.pauseWhenHot)
            .apply()
    }

    fun setActiveModel(modelId: String?) {
        _activeModel.value = modelId
        prefs.edit().putString(KEY_ACTIVE, modelId).apply()
    }

    /** This install's `devices.device_id` (made once, kept across launches). */
    val deviceId: String
        get() = synchronized(this) {
            prefs.getString(KEY_DEVICE_ID, null) ?: "android-${UUID.randomUUID()}".also {
                prefs.edit().putString(KEY_DEVICE_ID, it).commit()
            }
        }

    /** The accounts whose phone row exists (registered while the switch was on). */
    fun boundAccounts(): Set<String> = prefs.getStringSet(KEY_BOUND, emptySet()).orEmpty()

    fun setBound(accountId: String, bound: Boolean) = synchronized(this) {
        val next = boundAccounts().toMutableSet().apply { if (bound) add(accountId) else remove(accountId) }
        prefs.edit().putStringSet(KEY_BOUND, next).apply()
    }

    /** The deviceId [accountId]'s `installs.register` carries: set while the
     *  switch is on and the account's phone row exists, else null. */
    fun installDeviceId(accountId: String): String? =
        if (_limits.value.enabled && accountId in boundAccounts()) deviceId else null

    private companion object {
        const val PREFS = "exp.phoneRunner"
        const val KEY_ENABLED = "enabled"
        const val KEY_CHARGING = "onlyWhileCharging"
        const val KEY_MIN_BATTERY = "minBatteryPercent"
        const val KEY_HOT = "pauseWhenHot"
        const val KEY_ACTIVE = "activeModel"
        const val KEY_DEVICE_ID = "deviceId"
        const val KEY_BOUND = "boundAccounts"
    }
}
