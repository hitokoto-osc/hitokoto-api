// This module is intended to impl warppers of NeteaseCloudMusicApi
import { neteasePicKey } from './_sdk_utils.ts'

/**
 * Get picture url by pictureID
 * @param {string} pictureID pictureID
 * @param {number} size the picture size
 */
export const getPictureURL = (pictureID: string, size: number = 300) => {
  return `https://p3.music.126.net/${neteasePicKey(
    pictureID,
  )}/${pictureID}.jpg?param=${size}y${size}`
}
