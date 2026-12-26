package dev.rustbrowser.e2e

import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import java.util.regex.Pattern
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** What the browser keeps away from websites, and from the people behind them. */
@RunWith(AndroidJUnit4::class)
class PrivacyTest : FeatureTest() {
    private fun onAds() = site.page(
        "/ads", "Ads", "#fff",
        """<h1>Ads</h1><script>
           // Named without their addresses, which the lists would also find in what the page says.
           const wanted = { ad: 'https://ad.doubleclick.net/ad.js', tracker: 'https://www.google-analytics.com/analytics.js' };
           for (const [name, url] of Object.entries(wanted)) {
             const script = document.createElement('script');
             script.onload = () => say((name == 'tracker' && isStandIn() ? 'replaced ' : 'loaded ') + name); script.onerror = () => say('failed ' + name);
             script.src = url; document.head.append(script);
           }
           // The lists have the app answer in place of this tracker, because pages wait for it.
           // The real one remembers what it is told.
           function isStandIn() {
             return ga.create('UA-1-1', 'none').get('trackingId') !== 'UA-1-1';
           }</script>""",
    )

    @Test
    fun adsAreBlockedUnlessTheShieldIsDown() {
        onAds()
        open("/ads", "Ads")
        site.waitForWords("failed ad")
        site.waitForWords("replaced tracker")
        app.see(By.desc("2 requests blocked on this page"))
        site.forget()
        app.tap(By.descStartsWith("About this site"))
        app.see(By.textContains("The connection is not encrypted"))
        app.screenshot("site-info")
        app.tap("Shields")
        app.see("Shields are up")
        app.see("2 trackers and ads blocked on this site")
        // Who it was, by name.
        app.tap("Blocked items")
        app.see("ad.doubleclick.net")
        app.see("www.google-analytics.com")
        app.screenshot("shields")
        app.tap(By.desc("Block ads and trackers on this site"))
        // The page loads again, and now the script comes from the internet.
        site.waitForWords("loaded tracker")
        app.see("Shields are down")
        app.screenshot("shields-down")
        app.back()
        app.see(By.desc("Ads and trackers are allowed on this site"))
        site.forget()
        app.turnShield()
        site.waitForWords("replaced tracker")
    }

    /** What is chosen in the panel counts for this site, also after a restart. */
    @Test
    fun aSiteKeepsItsOwnShields() {
        site.page(
            "/scripts", "Scripts", "#fff",
            "<h1>Scripts</h1><noscript>It rests</noscript><script>say('a script ran')</script>",
        )
        open("/scripts", "Scripts")
        site.waitForWords("a script ran")
        site.forget()
        app.openShields()
        app.tapInList("Block scripts")
        app.waitUntil("the page loads again") { site.hits("/scripts") == 1 }
        app.back()
        app.seeInPage("It rests")
        assertFalse(site.heard("a script ran"))
        SystemClock.sleep(3_000)

        app.start()
        site.forget()
        app.type(site.url("/scripts"))
        app.seeInPage("It rests")
        assertFalse(site.heard("a script ran"))
        app.openShields()
        app.tapInList("Block scripts")
        site.waitForWords("a script ran")

        // One tap forgets all of it.
        site.forget()
        app.tapInList("Block scripts")
        app.waitUntil("the page loads without scripts") { site.hits("/scripts") == 1 }
        SystemClock.sleep(1_000)
        assertFalse(site.heard("a script ran"))
        app.tapInList("Clear blocked items and reset")
        site.waitForWords("a script ran")
    }

    /** The numbers on the start page are what was really blocked, and they stay. */
    @Test
    fun theStartPageCountsWhatWasBlocked() {
        fun counted(): List<String> {
            // The counters run up to their value.
            app.see(By.res("shield-card"))
            SystemClock.sleep(1_500)
            return app.see(By.res("shield-card")).findObjects(By.pkg(APP)).mapNotNull { it.text }
        }
        app.see(By.res("start-page"))
        assertTrue("${counted()}", "0" in counted())
        onAds()
        open("/ads", "Ads")
        app.see(By.desc("2 requests blocked on this page"))
        app.goHome()
        app.see(By.res("start-page"))
        app.waitUntil("both are counted") { "2" in counted() }
        app.screenshot("start-page-counts")
        // Written a little later.
        SystemClock.sleep(3_000)
        app.start()
        app.goHome()
        app.waitUntil("they are still counted") { "2" in counted() }
    }

    @Test
    fun theBlockListsCanBeUpdated() {
        app.openSettings()
        app.setting("Update the block lists now")
        app.see("The block lists are up to date.", 120_000)
        app.leaveSettings()
        app.type("about:adblock")
        app.see("Block lists")
        app.see(By.textContains("updated "))
        app.screenshot("about-adblock")
        app.back()
        onAds()
        open("/ads", "Ads")
        site.waitForWords("replaced tracker")
    }

    @Test
    fun clickIdentifiersAreRemoved() {
        site.page(
            "/shop", "Shop", "#fff",
            "<h1>Shop</h1><a class=big href='/item?id=7&utm_source=mail&fbclid=abc'>Buy</a>",
        )
        site.page("/item", "Item")
        open("/shop", "Shop")
        app.tapInPage("Buy")
        app.seeInPage("Item")
        assertEquals(listOf("/item?id=7"), site.requests.filter { it.path == "/item" }.map { it.target })
        app.openSettings()
        app.setting("Clean links")
        app.leaveSettings()
        open("/shop", "Shop")
        app.tapInPage("Buy")
        app.waitUntil("the whole address arrives") {
            site.requests.any { it.target == "/item?id=7&utm_source=mail&fbclid=abc" }
        }
    }

    @Test
    fun sitesAreAskedNotToSellData() {
        site.page("/gpc", "Signal", "#fff", "<h1>Signal</h1><script>say('gpc ' + navigator.globalPrivacyControl)</script>")
        open("/gpc", "Signal")
        site.waitForWords("gpc true")
        assertEquals("1", site.requests.first { it.path == "/gpc" }.headers["sec-gpc"])
        app.openSettings()
        app.setting("Ask sites not to sell my data")
        app.leaveSettings()
        site.forget()
        app.type(site.url("/gpc"))
        app.waitUntil("the page is asked for") { site.hits("/gpc") > 0 }
        assertEquals(null, site.requests.first { it.path == "/gpc" }.headers["sec-gpc"])
    }

    /** Needs the internet, because pages on this device are exempt. */
    @Test
    fun onlySecureConnections() {
        app.type("http://example.com")
        app.seeInPage("Example Domain")
        val report = app.report()
        assertTrue(report, "TLS: verified" in report)
        app.type("http://neverssl.com")
        // It either refuses encryption or answers with a wrong one.
        app.see(By.text(Pattern.compile("No secure (version of this site|connection)")), 60_000)
        app.screenshot("no-secure-version")
        app.tap("Continue without encryption")
        app.waitUntil("the site is there") { "NeverSSL" in app.pageTexts() }
        app.see(By.descContains("not secure"))
    }

    @Test
    fun theCertificateCanBeSeen() {
        app.type("https://example.com")
        app.seeInPage("Example Domain")
        app.tap(By.descContains("secure connection"))
        app.see(By.textContains("The connection is encrypted"))
        app.tap("Show certificate")
        app.see("SHA-256 fingerprint")
        app.screenshot("certificate")
        assertTrue(app.visibleTexts(), "example.com" in app.visibleTexts())
        Log.i("E2E", "RESULT certificate ${app.visibleTexts().take(600)}")
    }

    @Test
    fun clearingDeletesDataOfSites() {
        site.page(
            "/keep", "Keep", "#fff",
            """<h1>Keep</h1><script>say('was:' + document.cookie + ':' + localStorage.kept);
               document.cookie = 'kept=1;max-age=9999'; localStorage.kept = '1'</script>""",
        )
        open("/keep", "Keep")
        site.waitForWords("was::undefined")
        app.menu("Reload")
        site.waitForWords("was:kept=1:1")
        site.forget()
        app.menu("Clear browsing data")
        app.screenshot("clear-data")
        app.tap("Clear")
        SystemClock.sleep(4_000)
        app.type(site.url("/keep?again"))
        site.waitForWords("was::undefined")
        app.menu("History")
        app.see("Keep")
        assertEquals("only the visit after that", 1, app.device.findObjects(By.text("Keep")).size)
    }
}
