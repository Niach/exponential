package com.exponential.app.domain

import at.exponential.domain.ffi.DcDiffTreeKind
import at.exponential.domain.ffi.DcDiffTreeNode
import at.exponential.domain.ffi.DcFast.diffFileTree as dcDiffFileTree
import at.exponential.domain.ffi.DcFast.diffRenderTree

/**
 * EXP-916: the file TREE a Changes surface lists beside its file cards (the
 * file sheet on a phone), byte-locked by `fixtures/diff/tree.json`.
 * #EXP-2452: a thin wrapper over the Rust domain core (`domain::diff_tree`
 * through `domain-ffi`'s `diff_file_tree` / `diff_render_tree`).
 *
 * Rules (the core's): directories before files, each sorted by the
 * lower-cased name then the raw name (code-unit order); a lone child
 * directory compacts into its parent (`apps/web/src`); a directory's counts
 * are its subtree sums; a non-blank query returns a FLAT list of the matching
 * FILE nodes (case-insensitive substring of the path) in INPUT order.
 */
object DiffTree {

    enum class Kind(val wire: String) { DIR("dir"), FILE("file") }

    data class Node(
        val kind: Kind,
        /** The full path from the root (`apps/web/src` for a compacted dir). */
        val path: String,
        /** The label: the last segment, or the compacted chain `a/b/c`. */
        val name: String,
        val additions: Int,
        val deletions: Int,
        /** Files in the subtree (1 for a file). */
        val files: Int,
        /** The index into the input `files`; -1 for a directory. */
        val index: Int,
        val children: List<Node>,
    )

    private fun of(node: DcDiffTreeNode): Node = Node(
        kind = if (node.kind == DcDiffTreeKind.DIR) Kind.DIR else Kind.FILE,
        path = node.path,
        name = node.name,
        additions = node.additions,
        deletions = node.deletions,
        files = node.files.toInt(),
        index = node.index?.toInt() ?: -1,
        children = node.children.map { of(it) },
    )

    private fun dc(node: Node): DcDiffTreeNode = DcDiffTreeNode(
        kind = if (node.kind == Kind.DIR) DcDiffTreeKind.DIR else DcDiffTreeKind.FILE,
        path = node.path,
        name = node.name,
        additions = node.additions,
        deletions = node.deletions,
        files = node.files.toLong(),
        index = node.index.takeIf { it >= 0 }?.toLong(),
        children = node.children.map { dc(it) },
    )

    /** The tree never reads a hunk: only paths and counts cross. */
    fun diffFileTree(files: List<Diff.File>, query: String = ""): List<Node> =
        dcDiffFileTree(files.map { Diff.dc(it, withHunks = false) }, query).map { of(it) }

    /**
     * The byte-lock projection: one line per node, two spaces per depth, a
     * directory as `name +a -d (files)` and a file as `name +a -d`.
     */
    fun renderDiffTree(nodes: List<Node>): List<String> = diffRenderTree(nodes.map { dc(it) })
}
