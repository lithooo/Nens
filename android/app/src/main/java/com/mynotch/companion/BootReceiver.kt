package com.mynotch.companion

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (Prefs.getPairedPc(context) != null) {
            MyNotchReceiverService.start(context)
        }
    }
}
