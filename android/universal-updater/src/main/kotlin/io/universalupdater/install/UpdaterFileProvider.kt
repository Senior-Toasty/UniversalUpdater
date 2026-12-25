package io.universalupdater.install

import androidx.core.content.FileProvider

/**
 * Restricted [FileProvider] subclass avoiding authority collisions with host app providers.
 * Only exposes `filesDir/universal_updater/verified/` per `universal_updater_file_paths.xml`.
 */
class UpdaterFileProvider : FileProvider()
