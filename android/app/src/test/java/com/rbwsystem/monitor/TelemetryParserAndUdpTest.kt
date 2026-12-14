package com.rbwsystem.monitor

import com.rbwsystem.monitor.model.TelemetryParser
import com.rbwsystem.monitor.model.TelemetryPayload
import com.rbwsystem.monitor.theme.DarkPalette
import com.rbwsystem.monitor.theme.diskUsedColor
import com.rbwsystem.monitor.theme.gpuTempColor
import com.rbwsystem.monitor.theme.loadColor
import com.rbwsystem.monitor.theme.smartHealthColor
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress

class TelemetryParserAndUdpTest {

    @Test
    fun parsesPlanJsonSchemaAccurately() {
        val sampleJson = """
            {
              "cpu_load": 28,
              "cpu_clock_ghz": 4.12,
              "gpu_load": 68,
              "gpu_temp": 61,
              "gpu_power_w": 64,
              "gpu_clock_mhz": 1746,
              "vram_used_gb": 2.6,
              "vram_total_gb": 4.0,
              "ram_used_gb": 12.8,
              "ram_total_gb": 32.0,
              "net_down_mbps": 68.4,
              "net_up_mbps": 14.2,
              "disks": [
                {
                  "index": 0,
                  "letters": "C:",
                  "bus": "NVMe",
                  "used_gb": 245,
                  "total_gb": 500,
                  "free_gb": 255,
                  "used_pct": 49,
                  "read_mbs": 412.5,
                  "write_mbs": 128.0,
                  "health_pct": 96,
                  "health_status": "Good"
                }
              ]
            }
        """.trimIndent()

        val payload = TelemetryParser.parse(sampleJson).getOrThrow()
        assertEquals(28, payload.cpuLoad)
        assertEquals("4.12", payload.cpuClockText)
        assertEquals(68, payload.gpuLoad)
        assertEquals("61", payload.gpuTempText)
        assertEquals("64", payload.gpuPowerText)
        assertEquals("1746", payload.gpuClockText)
        assertEquals(65, payload.vramPct)
        assertEquals(40, payload.ramPct)
        assertEquals("68.4", payload.netDownText)
        assertEquals("14.2", payload.netUpText)
        assertEquals(1, payload.disks.size)

        val disk = payload.disks[0]
        assertEquals("C:", disk.letters)
        assertEquals("NVMe", disk.bus)
        assertEquals(255L, disk.freeGb)
        assertEquals("412.5", disk.readText)
        assertEquals("128.0", disk.writeText)
        assertEquals(96, disk.healthPct)
        assertEquals("Good", disk.healthStatus)
    }

    @Test
    fun parsesOnboardGpuNegativeOneCleanly() {
        val json = """
            {
              "cpu_load": 12,
              "cpu_clock_ghz": 3.45,
              "gpu_load": 25,
              "gpu_temp": -1,
              "gpu_power_w": -1,
              "gpu_clock_mhz": -1,
              "vram_used_gb": 1.2,
              "vram_total_gb": 8.0,
              "ram_used_gb": 9.0,
              "ram_total_gb": 16.0,
              "net_down_mbps": 0.05,
              "net_up_mbps": 0.4,
              "disks": []
            }
        """.trimIndent()

        val payload = TelemetryParser.parse(json).getOrThrow()
        assertEquals("--", payload.gpuTempText)
        assertEquals("--", payload.gpuPowerText)
        assertEquals("--", payload.gpuClockText)
        assertEquals("0.05", payload.netDownText)
        assertEquals("0.4", payload.netUpText)
        assertTrue(payload.disks.isEmpty())
    }

    @Test
    fun colorThresholdsMatchPcRules() {
        assertEquals(DarkPalette.green, loadColor(64, DarkPalette))
        assertEquals(DarkPalette.yellow, loadColor(65, DarkPalette))
        assertEquals(DarkPalette.yellow, loadColor(84, DarkPalette))
        assertEquals(DarkPalette.red, loadColor(85, DarkPalette))

        assertEquals(DarkPalette.green, gpuTempColor(69, DarkPalette))
        assertEquals(DarkPalette.yellow, gpuTempColor(70, DarkPalette))
        assertEquals(DarkPalette.yellow, gpuTempColor(82, DarkPalette))
        assertEquals(DarkPalette.red, gpuTempColor(83, DarkPalette))

        assertEquals(DarkPalette.green, diskUsedColor(74, DarkPalette))
        assertEquals(DarkPalette.yellow, diskUsedColor(75, DarkPalette))
        assertEquals(DarkPalette.yellow, diskUsedColor(89, DarkPalette))
        assertEquals(DarkPalette.red, diskUsedColor(90, DarkPalette))

        assertEquals(DarkPalette.green, smartHealthColor(80, DarkPalette))
        assertEquals(DarkPalette.yellow, smartHealthColor(79, DarkPalette))
        assertEquals(DarkPalette.yellow, smartHealthColor(50, DarkPalette))
        assertEquals(DarkPalette.red, smartHealthColor(49, DarkPalette))
    }

    @Test
    fun receivesAndParsesLocalUdpPacket() {
        val receiver = DatagramSocket(0, InetAddress.getByName("127.0.0.1")).apply {
            soTimeout = 2000
        }
        val sender = DatagramSocket()
        try {
            val raw = """
                {"cpu_load":42,"cpu_clock_ghz":3.90,"gpu_load":55,"gpu_temp":58,"gpu_power_w":110,"gpu_clock_mhz":1890,"vram_used_gb":3.1,"vram_total_gb":8.0,"ram_used_gb":14.2,"ram_total_gb":32.0,"net_down_mbps":120.5,"net_up_mbps":18.7,"disks":[]}
            """.trimIndent().toByteArray(Charsets.UTF_8)

            val outPacket = DatagramPacket(raw, raw.size, InetAddress.getByName("127.0.0.1"), receiver.localPort)
            sender.send(outPacket)

            val buf = ByteArray(4096)
            val inPacket = DatagramPacket(buf, buf.size)
            receiver.receive(inPacket)

            val decoded = String(inPacket.data, inPacket.offset, inPacket.length, Charsets.UTF_8)
            val parsed: TelemetryPayload = TelemetryParser.parse(decoded).getOrThrow()
            assertEquals(42, parsed.cpuLoad)
            assertEquals(55, parsed.gpuLoad)
            assertEquals(58, parsed.gpuTemp)
            assertEquals("120.5", parsed.netDownText)
        } finally {
            sender.close()
            receiver.close()
        }
    }
}
