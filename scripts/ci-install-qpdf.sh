#!/usr/bin/env bash
#
# ci-install-qpdf.sh -- install the pinned qpdf oracle in CI on Linux or
# macOS from qpdf's own release archive, checked against the release's
# SHA-256 list, and put its bin/ on GITHUB_PATH.
#
# Required env: QPDF_VERSION, RUNNER_OS, RUNNER_ARCH, RUNNER_TEMP, GITHUB_PATH
# (all set by GitHub Actions; QPDF_VERSION by ci.yml).
set -euo pipefail

case "${RUNNER_OS}-${RUNNER_ARCH}" in
  Linux-X64) asset="qpdf-${QPDF_VERSION}-bin-linux-x86_64.zip" ;;
  Linux-ARM64) asset="qpdf-${QPDF_VERSION}-bin-linux-aarch64.zip" ;;
  macOS-ARM64) asset="qpdf-${QPDF_VERSION}-bin-macos-arm64.zip" ;;
  macOS-X64) asset="qpdf-${QPDF_VERSION}-bin-macos-x86_64.zip" ;;
  *) echo "no qpdf ${QPDF_VERSION} release archive for ${RUNNER_OS}-${RUNNER_ARCH}" >&2; exit 1 ;;
esac
release_url="https://github.com/qpdf/qpdf/releases/download/v${QPDF_VERSION}"
archive="${RUNNER_TEMP}/${asset}"
checksums="${RUNNER_TEMP}/qpdf-${QPDF_VERSION}.sha256"
install_dir="${RUNNER_TEMP}/qpdf-${QPDF_VERSION}"

curl --fail --silent --show-error --location --retry 3 --output "${archive}" "${release_url}/${asset}"
curl --fail --silent --show-error --location --retry 3 --output "${checksums}" \
  "${release_url}/qpdf-${QPDF_VERSION}.sha256"
expected="$(awk -v archive="${asset}" '$2 == archive { print $1; exit }' "${checksums}")"
if command -v sha256sum >/dev/null; then
  actual="$(sha256sum "${archive}" | awk '{ print $1 }')"
else
  actual="$(shasum -a 256 "${archive}" | awk '{ print $1 }')"
fi
test -n "${expected}"
test "${actual}" = "${expected}"

mkdir -p "${install_dir}"
unzip -q "${archive}" -d "${install_dir}"
printf '%s\n' "${install_dir}/bin" >> "${GITHUB_PATH}"

# Differential tests run /usr/bin/qpdf (and fix-qdf, zlib-flate) by absolute
# path, where the distribution package used to put them. Link the pinned
# release there on Linux so those tests use it instead of skipping or finding
# another build. The binaries locate their bundled libraries relative to their
# real path, so the links work.
if [[ "${RUNNER_OS}" == "Linux" ]]; then
  for tool in "${install_dir}"/bin/*; do
    sudo ln -sf "${tool}" "/usr/bin/$(basename "${tool}")"
  done
  /usr/bin/qpdf --version | head -n 1
fi
