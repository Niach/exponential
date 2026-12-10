package com.exponential.app.domain

import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** #EXP-2302: a fixture ctx's optional `peers` (device-models.json ctx.peers). */
internal fun fixturePeers(ctx: JsonObject): List<DeviceModels.Peer>? {
    val raw = ctx["peers"]
    if (raw == null || raw is JsonNull) return null
    return raw.jsonArray.map { e ->
        val p = e.jsonObject
        val models = p["models"]
        DeviceModels.Peer(
            deviceId = p.getValue("deviceId").jsonPrimitive.content,
            device = p.getValue("device").jsonPrimitive.content,
            online = p.getValue("online").jsonPrimitive.boolean,
            models = if (models == null || models is JsonNull) null else DeviceModels.fromJson(models.jsonObject),
        )
    }
}
